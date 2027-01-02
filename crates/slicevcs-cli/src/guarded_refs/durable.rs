//! Durable trusted-local *proposal* slot. Its single-record visibility
//! boundary is not the Jujutsu operation heads store.
use super::*;
use serde::{Deserialize, Serialize};
use std::{fs::{self, File, OpenOptions}, io::{Read, Write}, os::unix::fs::DirBuilderExt};

const MAX_RECORD: u64 = 64 * 1024;
const STATE: &str = "checkpoint.json";
const LOCK: &str = "checkpoint.lock";

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    version: u32,
    tenant: Identity,
    repository: Identity,
    root: Identity,
    namespace: String,
    name: String,
    actor: String,
    fingerprint: String,
    principal_kind: String,
    principal_id: String,
    generation: u64,
    // Retain the last complete authenticated proposal, including a deletion.
    // None denotes the explicitly created, empty initial checkpoint only.
    wire: Option<Vec<u8>>,
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct Checkpoint {
    pub sequence: u64,
    pub target: Option<signed_refs::CommitId>,
    pub generation: NonZeroU64,
}

/// The directory and all its ancestors must be trusted, private local disk.
/// A stable lock inode is never removed; all cooperating processes use it.
/// No raw access by peers; no shared network filesystem or cloned checkpoint.
pub struct DurableGuardedRef {
    guard: GuardedRef,
    directory: PathBuf,
}

impl DurableGuardedRef {
    /// Explicitly initialize a *new* directory. Existing directories, even
    /// incomplete ones after a crash, are never reset. This operation must
    /// be invoked only by trusted administration with an authoritative epoch.
    pub fn initialize(
        directory: PathBuf, authority: Arc<TenantAuthority>, scope: Scope,
        trust: TrustConfig, session: &Session,
    ) -> Result<Self, Rejected> {
        let this = Self::construct(directory, authority, scope, trust)?;
        this.authorized(session, || {
            fs::DirBuilder::new().mode(0o700).create(&this.directory).map_err(|_| Rejected)?;
            OpenOptions::new().read(true).write(true).create_new(true)
                .open(this.directory.join(LOCK)).and_then(|f| f.sync_all()).map_err(|_| Rejected)?;
            let _lock = this.lock()?;
            this.save(&this.record(session.access.generation, None), || {}, || {})?;
            // Also make the directory entry itself durable.
            File::open(this.directory.parent().ok_or(Rejected)?)
                .and_then(|f| f.sync_all()).map_err(|_| Rejected)?;
            Ok(())
        })?;
        Ok(this)
    }

    /// Recover only from the published checkpoint. Orphan temporary files
    /// are deliberately ignored, never promoted. Missing or damaged state
    /// is an error, NOT a fresh sequence-zero slot.
    pub fn open(
        directory: PathBuf, authority: Arc<TenantAuthority>, scope: Scope,
        trust: TrustConfig, session: &Session,
    ) -> Result<Self, Rejected> {
        let this = Self::construct(directory, authority, scope, trust)?;
        this.checkpoint(session)?;
        Ok(this)
    }

    fn construct(directory: PathBuf, authority: Arc<TenantAuthority>, scope: Scope, trust: TrustConfig) -> Result<Self, Rejected> {
        if !directory.is_absolute() || directory.parent().is_none() { return Err(Rejected); }
        let empty = State::new(scope, 0, None).map_err(|_| Rejected)?;
        Ok(Self { guard: GuardedRef::new(authority, empty, trust)?, directory })
    }

    fn authorized<T>(&self, session: &Session, f: impl FnOnce() -> Result<T, Rejected>) -> Result<T, Rejected> {
        if session.tenant != self.guard.authority.tenant || session.access.principal != self.guard.principal {
            return Err(Rejected);
        }
        self.guard.authority.policy.with_authorized(
            &session.access, &self.guard.acl_scope, Action::Publish, f
        ).map_err(|_| Rejected)?
    }

    fn lock(&self) -> Result<File, Rejected> {
        // Never create or unlink the lock during open/recovery. Its inode
        // must remain stable for all processes; the directory is trusted.
        let file = OpenOptions::new().read(true).write(true).open(self.directory.join(LOCK)).map_err(|_| Rejected)?;
        if !file.metadata().map_err(|_| Rejected)?.is_file() { return Err(Rejected); }
        file.lock().map_err(|_| Rejected)?;
        Ok(file)
    }

    fn record(&self, generation: NonZeroU64, wire: Option<Vec<u8>>) -> Record {
        let g = &self.guard;
        let (kind, id) = match &g.principal {
            Principal::Human(id) => ("human", id),
            Principal::Service(id) => ("service", id),
            Principal::Agent(id) => ("agent", id),
        };
        Record {
            version: 1, tenant: g.authority.tenant,
            repository: *g.scope.repository(), root: *g.scope.root(),
            namespace: g.scope.namespace().to_owned(), name: g.scope.name().to_owned(),
            actor: g.trust.actor.clone(), fingerprint: g.trust.fingerprint.clone(),
            principal_kind: kind.to_owned(), principal_id: id.as_str().to_owned(),
            generation: generation.get(), wire,
        }
    }

    fn read(&self) -> Result<(Checkpoint, State), Rejected> {
        let mut bytes = Vec::new();
        File::open(self.directory.join(STATE)).map_err(|_| Rejected)?
            .take(MAX_RECORD + 1).read_to_end(&mut bytes).map_err(|_| Rejected)?;
        if bytes.len() as u64 > MAX_RECORD { return Err(Rejected); }
        let persisted: Record = serde_json::from_slice(&bytes).map_err(|_| Rejected)?;
        let generation = NonZeroU64::new(persisted.generation).ok_or(Rejected)?;
        let expected = self.record(generation, None);
        if persisted.version != expected.version || persisted.tenant != expected.tenant
            || persisted.repository != expected.repository || persisted.root != expected.root
            || persisted.namespace != expected.namespace || persisted.name != expected.name
            || persisted.actor != expected.actor || persisted.fingerprint != expected.fingerprint
            || persisted.principal_kind != expected.principal_kind || persisted.principal_id != expected.principal_id {
            return Err(Rejected);
        }
        let (sequence, target) = match &persisted.wire {
            None => (0, None),
            Some(wire) => {
                let (ad, _) = signed_refs::decode_wire(wire).map_err(|_| Rejected)?;
                let binding = ad.policy_binding().ok_or(Rejected)?;
                if ad.scope() != &self.guard.scope || ad.actor() != self.guard.trust.actor
                    || ad.key() != self.guard.trust.fingerprint
                    || binding.tenant() != &expected.tenant || binding.generation() != generation {
                    return Err(Rejected);
                }
                // Re-authenticate the last record on recovery. Changed trust
                // material that no longer verifies it requires administrator
                // recovery, never rollback to an empty checkpoint.
                let previous = State::new(self.guard.scope.clone(), ad.sequence() - 1, ad.expected().copied())
                    .map_err(|_| Rejected)?;
                let verified = signed_refs::verify_ssh_transition(wire, &self.guard.grant, &previous,
                    &self.guard.trust.ssh_keygen, &self.guard.trust.allowed_signers,
                    self.guard.trust.revocation_list.as_deref()).map_err(|_| Rejected)?;
                (verified.next().sequence(), verified.next().target().copied())
            }
        };
        let state = State::new(self.guard.scope.clone(), sequence, target).map_err(|_| Rejected)?;
        Ok((Checkpoint { sequence, target, generation }, state))
    }

    fn save(&self, record: &Record, before_replace: impl FnOnce(), after_replace: impl FnOnce()) -> Result<(), Rejected> {
        let bytes = serde_json::to_vec(record).map_err(|_| Rejected)?;
        if bytes.len() as u64 > MAX_RECORD { return Err(Rejected); }
        let mut staging = tempfile::NamedTempFile::new_in(&self.directory).map_err(|_| Rejected)?;
        staging.write_all(&bytes).and_then(|_| staging.as_file().sync_all()).map_err(|_| Rejected)?;
        // Failure before rename leaves the previous checkpoint intact.
        before_replace();
        staging.persist(self.directory.join(STATE)).map_err(|_| Rejected)?;
        // No success receipt before directory sync. Failure here means
        // outcome unknown; callers must explicitly read the checkpoint.
        after_replace();
        File::open(&self.directory).and_then(|f| f.sync_all()).map_err(|_| Rejected)?;
        Ok(())
    }

    /// Trusted recovery/status. Never returned to an untrusted peer without
    /// separate authentication; the same Publish authorization is required.
    pub fn checkpoint(&self, session: &Session) -> Result<Checkpoint, Rejected> {
        self.authorized(session, || {
            let _lock = self.lock()?;
            let (checkpoint, _) = self.read()?;
            if session.access.generation < checkpoint.generation { return Err(Rejected); }
            // Recover a rename that completed before the writer could sync.
            File::open(&self.directory).and_then(|f| f.sync_all()).map_err(|_| Rejected)?;
            Ok(checkpoint)
        })
    }

    pub fn accept(&self, session: &Session, input: &[u8]) -> Result<ProposalReceipt, Rejected> {
        self.accept_inner(session, input, || {}, || {})
    }

    fn accept_inner(
        &self, session: &Session, input: &[u8],
        before_replace: impl FnOnce(), after_replace: impl FnOnce(),
    ) -> Result<ProposalReceipt, Rejected> {
        self.authorized(session, || {
            let _lock = self.lock()?;
            let (checkpoint, state) = self.read()?;
            if session.access.generation < checkpoint.generation { return Err(Rejected); }
            let (ad, _) = signed_refs::decode_wire(input).map_err(|_| Rejected)?;
            let binding = ad.policy_binding().ok_or(Rejected)?;
            if binding.tenant() != &session.tenant || binding.generation() != session.access.generation {
                return Err(Rejected);
            }
            let verified = signed_refs::verify_ssh_transition(input, &self.guard.grant, &state,
                &self.guard.trust.ssh_keygen, &self.guard.trust.allowed_signers,
                self.guard.trust.revocation_list.as_deref()).map_err(|_| Rejected)?;
            let sequence = verified.next().sequence();
            self.save(&self.record(session.access.generation, Some(input.to_vec())), before_replace, after_replace)?;
            Ok(ProposalReceipt { sequence })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::authorization::{Effect, PrincipalId, Rule, Subject};
    use crate::signed_refs::{Advertisement, PolicyBinding, sign_ssh_advertisement};
    use std::{path::Path, process::{Command, Child}};
    const TENANT: Identity = [8; 32];
    const ACTOR: &str = "alice@example.invalid";
    const SSH: &str = "/usr/bin/ssh-keygen";

    fn epoch(n: u64) -> NonZeroU64 { NonZeroU64::new(n).unwrap() }
    fn scope() -> Scope { Scope::new([1;32], [2;32], "alice".into(), "heads/main".into()).unwrap() }
    fn principal() -> Principal { Principal::Human(PrincipalId::new("alice").unwrap()) }
    fn session(generation: u64) -> Session {
        Session { tenant: TENANT, access: AccessContext { principal: principal(), generation: epoch(generation) } }
    }
    fn authority(generation: u64) -> Arc<TenantAuthority> {
        Arc::new(TenantAuthority::new(TENANT, epoch(generation), Policy::new([Rule {
            subject: Subject::Principal(principal()), scope: authorization_scope(&scope()),
            action: Action::Publish, effect: Effect::Allow,
        }], [])).unwrap())
    }
    fn trust(root: &Path) -> TrustConfig {
        let output = Command::new(SSH).args(["-l", "-f"]).arg(root.join("key.pub")).output().unwrap();
        assert!(output.status.success());
        let fingerprint = String::from_utf8(output.stdout).unwrap().split_whitespace().nth(1).unwrap().to_owned();
        TrustConfig { actor: ACTOR.into(), fingerprint, principal: principal(),
            ssh_keygen: SSH.into(), allowed_signers: root.join("allowed_signers"), revocation_list: None }
    }
    fn signed(root: &Path, name: &str, generation: u64, seq: u64,
        expected: Option<signed_refs::CommitId>, target: Option<signed_refs::CommitId>) {
        let ad = Advertisement::new(scope(), ACTOR.into(), trust(root).fingerprint, seq, expected, target)
            .unwrap().bind_policy(PolicyBinding::new(TENANT, epoch(generation)).unwrap());
        fs::write(root.join(name), sign_ssh_advertisement(&ad, Path::new(SSH), &root.join("key")).unwrap()).unwrap();
    }
    fn reopen(root: &Path, generation: u64) -> Result<DurableGuardedRef, Rejected> {
        DurableGuardedRef::open(root.join("slot"), authority(generation), scope(), trust(root), &session(generation))
    }
    // Invoked as a separate test executable with an independently loaded
    // policy object, never a thread sharing the original GuardedRef mutex.
    #[test]
    fn worker() {
        let Some(root) = std::env::var_os("SLICESVC_DURABLE_TEST_ROOT") else { return; };
        let root = PathBuf::from(root);
        let mode = std::env::var("SLICESVC_DURABLE_TEST_MODE").unwrap();
        let name = std::env::var("SLICESVC_DURABLE_TEST_WIRE").unwrap();
        let generation = std::env::var("SLICESVC_DURABLE_TEST_EPOCH").unwrap().parse::<u64>().unwrap();
        let slot = reopen(&root, generation).unwrap();
        let wire = fs::read(root.join(name)).unwrap();
        let result = slot.accept_inner(&session(generation), &wire,
            || if mode == "before" { std::process::exit(71); },
            || if mode == "after" { std::process::exit(72); },
        );
        std::process::exit(if result.is_ok() { 0 } else { 73 });
    }

    fn spawn(root: &Path, name: &str, generation: u64, mode: &str) -> Child {
        Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "guarded_refs::durable::tests::worker", "--nocapture"])
            .env("SLICESVC_DURABLE_TEST_ROOT", root)
            .env("SLICESVC_DURABLE_TEST_MODE", mode)
            .env("SLICESVC_DURABLE_TEST_WIRE", name)
            .env("SLICESVC_DURABLE_TEST_EPOCH", generation.to_string())
            .spawn().unwrap()
    }

    #[test]
    fn cross_process_race_recovery_tombstone_and_crash_boundaries() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        assert!(Command::new(SSH).args(["-q","-t","ed25519","-N","","-f"])
            .arg(root.join("key")).status().unwrap().success());
        let pubkey = fs::read_to_string(root.join("key.pub")).unwrap();
        fs::write(root.join("allowed_signers"), format!("{ACTOR} {pubkey}")).unwrap();
        let slot = DurableGuardedRef::initialize(root.join("slot"), authority(1), scope(), trust(root), &session(1)).unwrap();
        assert_eq!(slot.checkpoint(&session(1)).unwrap().sequence, 0);
        assert!(DurableGuardedRef::initialize(root.join("slot"), authority(1), scope(), trust(root), &session(1)).is_err());
        signed(root, "a",1,1,None,Some([3;64]));
        signed(root, "b",1,1,None,Some([4;64]));
        let mut a = spawn(root,"a",1,"normal");
        let mut b = spawn(root,"b",1,"normal");
        let mut codes = [a.wait().unwrap().code().unwrap(), b.wait().unwrap().code().unwrap()];
        codes.sort();
        assert_eq!(codes,[0,73]);
        let cp = reopen(root,1).unwrap().checkpoint(&session(1)).unwrap();
        assert_eq!(cp.sequence,1);
        assert!(cp.target == Some([3;64]) || cp.target == Some([4;64]));
        for name in ["a","b"] {
            assert!(slot.accept(&session(1), &fs::read(root.join(name)).unwrap()).is_err());
        }
        // Deletion persists the sequence and binds the new policy epoch.
        signed(root,"delete",2,2,cp.target,None);
        assert_eq!(spawn(root,"delete",2,"normal").wait().unwrap().code(),Some(0));
        assert!(reopen(root,1).is_err()); // recorded generation floor
        let slot = reopen(root,2).unwrap();
        let tombstone = slot.checkpoint(&session(2)).unwrap();
        assert_eq!(tombstone, Checkpoint { sequence: 2, target: None, generation: epoch(2) });
        signed(root,"recreate",2,3,None,Some([5;64]));
        // Process exits after staging and syncing the file, BEFORE rename.
        assert_eq!(spawn(root,"recreate",2,"before").wait().unwrap().code(),Some(71));
        assert_eq!(reopen(root,2).unwrap().checkpoint(&session(2)).unwrap(),tombstone);
        // Exit after atomic replacement, BEFORE directory sync. Recovery
        // must observe the new state on this running OS and make it durable.
        // This is a process-exit fixture, not a power-cut simulation.
        assert_eq!(spawn(root,"recreate",2,"after").wait().unwrap().code(),Some(72));
        let recovered = reopen(root,2).unwrap();
        assert_eq!(recovered.checkpoint(&session(2)).unwrap(),
            Checkpoint { sequence:3, target:Some([5;64]), generation:epoch(2) });
        assert!(recovered.accept(&session(2), &fs::read(root.join("recreate")).unwrap()).is_err());
        signed(root,"rollback",1,4,Some([5;64]),Some([6;64]));
        assert!(recovered.accept(&session(2), &fs::read(root.join("rollback")).unwrap()).is_err());
        // Corrupt the trusted test file; no implicit reset or temp promotion.
        fs::write(root.join("slot").join(STATE), b"not-a-checkpoint").unwrap();
        assert!(reopen(root,2).is_err());
        assert!(DurableGuardedRef::initialize(root.join("slot"), authority(2), scope(), trust(root), &session(2)).is_err());
        println!("DURABLE_SIGNED_PROPOSAL_PASS");
    }

    #[test]
    fn refuses_unknown_checkpoint_version() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        assert!(Command::new(SSH).args(["-q","-t","ed25519","-N","","-f"])
            .arg(root.join("key")).status().unwrap().success());
        let pubkey = fs::read_to_string(root.join("key.pub")).unwrap();
        fs::write(root.join("allowed_signers"), format!("{ACTOR} {pubkey}")).unwrap();
        DurableGuardedRef::initialize(root.join("slot"), authority(1), scope(), trust(root), &session(1)).unwrap();
        let path = root.join("slot").join(STATE);
        let valid = fs::read(&path).unwrap();
        let mut record: Record = serde_json::from_slice(&valid).unwrap();
        // `Rejected` has no text, so first show that a rewrite alone is accepted.
        fs::write(&path, serde_json::to_vec(&record).unwrap()).unwrap();
        assert!(reopen(root, 1).is_ok());
        record.version = 2;
        let unknown = serde_json::to_vec(&record).unwrap();
        fs::write(&path, &unknown).unwrap();
        assert!(reopen(root, 1).is_err());
        assert_eq!(fs::read(&path).unwrap(), unknown);
        fs::write(&path, &valid).unwrap();
        assert!(reopen(root, 1).is_ok());
    }

    fn keys(root: &Path) {
        assert!(Command::new(SSH).args(["-q","-t","ed25519","-N","","-f"])
            .arg(root.join("key")).status().unwrap().success());
        let pubkey = fs::read_to_string(root.join("key.pub")).unwrap();
        fs::write(root.join("allowed_signers"), format!("{ACTOR} {pubkey}")).unwrap();
    }

    #[test]
    fn slot_keeps_the_kind_of_its_principal() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        keys(root);
        let alice = || PrincipalId::new("alice").unwrap();
        for (kind, other) in [("service", Principal::Service(alice())), ("agent", Principal::Agent(alice()))] {
            // Both principals have the grant, so only the slot can tell them apart.
            let rules = [principal(), other.clone()].map(|p| Rule {
                subject: Subject::Principal(p), scope: authorization_scope(&scope()),
                action: Action::Publish, effect: Effect::Allow,
            });
            let authority = Arc::new(TenantAuthority::new(TENANT, epoch(1), Policy::new(rules, [])).unwrap());
            let directory = root.join(kind);
            let own = Session { tenant: TENANT, access: AccessContext { principal: other.clone(), generation: epoch(1) } };
            let config = TrustConfig { principal: other, ..trust(root) };
            let slot = DurableGuardedRef::initialize(directory.clone(), authority.clone(), scope(), config, &own).unwrap();
            let path = directory.join(STATE);
            let before = fs::read(&path).unwrap();
            let record: Record = serde_json::from_slice(&before).unwrap();
            assert_eq!((record.principal_kind.as_str(), record.principal_id.as_str()), (kind, "alice"));
            assert_eq!(slot.checkpoint(&own).unwrap().sequence, 0);
            assert_eq!(slot.checkpoint(&session(1)), Err(Rejected));
            let foreign = Session { tenant: [7; 32], ..own };
            assert_eq!(slot.checkpoint(&foreign), Err(Rejected));
            assert!(DurableGuardedRef::open(directory, authority, scope(), trust(root), &session(1)).is_err());
            assert_eq!(fs::read(&path).unwrap(), before);
        }
    }

    #[test]
    fn saved_proposal_must_match_its_record() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        keys(root);
        let slot = DurableGuardedRef::initialize(root.join("slot"), authority(1), scope(), trust(root), &session(1)).unwrap();
        signed(root, "first", 1, 1, None, Some([3;64]));
        slot.accept(&session(1), &fs::read(root.join("first")).unwrap()).unwrap();
        let path = root.join("slot").join(STATE);
        let valid = fs::read(&path).unwrap();
        // Both are correctly signed. One belongs to another policy generation,
        // the other is a first proposal that expects an earlier target.
        signed(root, "generation", 2, 1, None, Some([3;64]));
        signed(root, "origin", 1, 1, Some([3;64]), Some([4;64]));
        for name in ["generation", "origin"] {
            let mut record: Record = serde_json::from_slice(&valid).unwrap();
            record.wire = Some(fs::read(root.join(name)).unwrap());
            let altered = serde_json::to_vec(&record).unwrap();
            fs::write(&path, &altered).unwrap();
            assert!(reopen(root, 1).is_err(), "{name}");
            assert_eq!(fs::read(&path).unwrap(), altered);
        }
        fs::write(&path, &valid).unwrap();
        assert_eq!(reopen(root, 1).unwrap().checkpoint(&session(1)).unwrap().sequence, 1);
    }
}
