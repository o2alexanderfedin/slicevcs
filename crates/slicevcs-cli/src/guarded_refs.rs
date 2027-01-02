//! Trusted, process-local guard for signed ref proposals.
//!
//! An accepted proposal advances a volatile candidate checkpoint, NOT a
//! Jujutsu bookmark. No untrusted input can supply the trust registry, policy
//! authority, SSH executable, key trust paths, or current checkpoint.
use crate::authorization::{self, AccessContext, Action, Policy, PolicyStore, Principal, ReplaceError};
use crate::signed_refs::{self, Identity, Scope, State, TrustedGrant};
use std::{fmt, num::NonZeroU64, path::PathBuf, sync::{Arc, Mutex}};

#[cfg(unix)]
pub mod durable;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rejected;
impl fmt::Display for Rejected {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("signed ref proposal rejected")
    }
}
impl std::error::Error for Rejected {}

/// One authority per stable tenant identity, supplied by the trusted service.
/// Its epoch and rules must eventually come from durable authoritative state.
pub struct TenantAuthority {
    tenant: Identity,
    policy: PolicyStore,
}

impl TenantAuthority {
    pub fn new(tenant: Identity, generation: NonZeroU64, policy: Policy) -> Result<Self, Rejected> {
        if tenant == [0; 32] { return Err(Rejected); }
        Ok(Self { tenant, policy: PolicyStore::new(generation, policy) })
    }

    /// Management-only update; no peer may call this through a request API.
    pub fn replace(
        &self,
        expected_generation: NonZeroU64,
        next: Policy,
    ) -> Result<NonZeroU64, ReplaceError> {
        self.policy.replace(expected_generation, next)
    }
}

/// Trusted session context. This is NOT a wire credential or deserialization
/// target; authenticate the caller and resolve the tenant and current epoch
/// before calling the boundary. The signed proposal must also bind both.
pub struct Session {
    pub tenant: Identity,
    pub access: AccessContext,
}

/// Derive the exact ACL scope from server-resolved stable protocol IDs, with
/// canonical lowercase hexadecimal encoding rather than caller aliases.
pub fn authorization_scope(scope: &Scope) -> authorization::Scope {
    fn hex(id: &Identity) -> String {
        const DIGITS: &[u8; 16] = b"0123456789abcdef";
        let mut result = String::with_capacity(64);
        for &b in id {
            result.push(char::from(DIGITS[(b >> 4) as usize]));
            result.push(char::from(DIGITS[(b & 15) as usize]));
        }
        result
    }
    authorization::Scope {
        // Scope::new validates nonzero fixed-width IDs; the generated ASCII
        // strings are exactly 64 characters accepted by the policy grammar.
        repository: authorization::RepositoryId::new(hex(scope.repository())).expect("canonical repository ID"),
        root: authorization::RootId::new(hex(scope.root())).expect("canonical root ID"),
    }
}

/// All fields come only from trusted server configuration. Create a single
/// guard per exact repository/root/namespace/ref. Do not reuse the same
/// authority/checkpoint IDs for a different tenant or deleted root.
pub struct TrustConfig {
    pub actor: String,
    pub fingerprint: String,
    pub principal: Principal,
    pub ssh_keygen: PathBuf,
    pub allowed_signers: PathBuf,
    pub revocation_list: Option<PathBuf>,
}

/// Accepted transition in the in-memory proposal ledger only. Neither content
/// reachability nor a durable publication receipt is implied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProposalReceipt {
    pub sequence: u64,
}

pub struct GuardedRef {
    authority: Arc<TenantAuthority>,
    principal: Principal,
    scope: Scope,
    acl_scope: authorization::Scope,
    grant: TrustedGrant,
    trust: TrustConfig,
    checkpoint: Mutex<State>,
}

impl GuardedRef {
    /// Initialize a guarded proposal slot with trusted state. Restore must
    /// use the actual committed checkpoint, not silently reset its sequence.
    pub fn new(authority: Arc<TenantAuthority>, current: State, trust: TrustConfig) -> Result<Self, Rejected> {
        if !trust.ssh_keygen.is_absolute()
            || !trust.allowed_signers.is_absolute()
            || trust.revocation_list.as_ref().is_some_and(|p| !p.is_absolute())
        {
            return Err(Rejected);
        }
        let scope = current.scope().clone();
        let grant = TrustedGrant::new(scope.clone(), trust.actor.clone(), trust.fingerprint.clone())
            .map_err(|_| Rejected)?;
        Ok(Self {
            authority,
            principal: trust.principal.clone(),
            acl_scope: authorization_scope(&scope),
            scope,
            grant,
            trust,
            checkpoint: Mutex::new(current),
        })
    }

    /// Check trusted tenant/principal, signed tenant/epoch, exact namespace and
    /// scope, current ACL Publish grant, actual SSH signature, previous
    /// sequence and expected target before advancing the candidate checkpoint.
    ///
    /// The policy read guard remains held through signature verification and
    /// the update; it serializes revocation with this bounded-size request in
    /// one process. The checkpoint lock serializes racing proposals. A trusted
    /// executable and trust files are required; no long-lived operations or
    /// async/remote publication is performed under these locks.
    ///
    /// All failures use one external error. This is not a guarantee against
    /// timing side channels or a production network endpoint.
    pub fn accept(&self, session: &Session, input: &[u8]) -> Result<ProposalReceipt, Rejected> {
        if session.tenant != self.authority.tenant || session.access.principal != self.principal {
            return Err(Rejected);
        }
        // This structural parse does not authenticate the signature. No
        // authority/path/checkpoint is derived from untrusted fields.
        let (ad, _) = signed_refs::decode_wire(input).map_err(|_| Rejected)?;
        let binding = ad.policy_binding().ok_or(Rejected)?;
        if binding.tenant() != &session.tenant
            || binding.generation() != session.access.generation
            || ad.scope() != &self.scope
        {
            return Err(Rejected);
        }
        self.authority.policy.with_authorized(
            &session.access, &self.acl_scope, Action::Publish, || {
                let mut current = self.checkpoint.lock().map_err(|_| Rejected)?;
                let verified = signed_refs::verify_ssh_transition(
                    input,
                    &self.grant,
                    &current,
                    &self.trust.ssh_keygen,
                    &self.trust.allowed_signers,
                    self.trust.revocation_list.as_deref(),
                ).map_err(|_| Rejected)?;
                // No unchecked callback, grant or mutable reference leaves
                // the scope of the authorization guard.
                let receipt = ProposalReceipt { sequence: verified.next().sequence() };
                *current = verified.next().clone();
                Ok(receipt)
            },
        ).map_err(|_| Rejected)?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::authorization::{Effect, PrincipalId, Rule, Subject};
    use crate::signed_refs::{Advertisement, PolicyBinding};

    const TENANT: Identity = [8; 32];
    const ACTOR: &str = "alice@example.invalid";
    const KEY: &str = "SHA256:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

    fn epoch(n: u64) -> NonZeroU64 { NonZeroU64::new(n).unwrap() }
    fn principal() -> Principal { Principal::Human(PrincipalId::new("alice").unwrap()) }
    fn scope() -> Scope { Scope::new([1; 32], [2; 32], "alice".into(), "heads/main".into()).unwrap() }
    fn session(generation: u64) -> Session {
        Session { tenant: TENANT, access: AccessContext { principal: principal(), generation: epoch(generation) } }
    }
    fn grant_policy(s: &Scope, action: Action) -> Policy {
        Policy::new([Rule {
            subject: Subject::Principal(principal()), scope: authorization_scope(s), action, effect: Effect::Allow,
        }], [])
    }
    fn config(key: &str) -> TrustConfig {
        TrustConfig {
            actor: ACTOR.into(), fingerprint: key.into(), principal: principal(),
            ssh_keygen: "/usr/bin/ssh-keygen".into(),
            allowed_signers: "/nonexistent/test-only".into(),
            revocation_list: None,
        }
    }
    fn ad(s: Scope, key: &str, generation: u64) -> Advertisement {
        Advertisement::new(s, ACTOR.into(), key.into(), 1, None, Some([3; 64])).unwrap()
            .bind_policy(PolicyBinding::new(TENANT, epoch(generation)).unwrap())
    }

    #[test]
    fn trusted_mapping_is_canonical_and_exact() {
        let s = scope();
        let ids = authorization_scope(&s);
        assert_eq!(ids.repository.as_str(), "01".repeat(32));
        assert_eq!(ids.root.as_str(), "02".repeat(32));
        let changed = Scope::new([1; 32], [3; 32], "alice".into(), "heads/main".into()).unwrap();
        assert_ne!(ids, authorization_scope(&changed));
        let auth = Arc::new(TenantAuthority::new(TENANT, epoch(1), Policy::default()).unwrap());
        let mut invalid = config(KEY);
        invalid.ssh_keygen = "ssh-keygen".into();
        assert!(GuardedRef::new(auth, State::new(s, 0, None).unwrap(), invalid).is_err());
    }

    #[test]
    fn wrong_scope_tenant_principal_and_missing_publish_deny_before_update() {
        let s = scope();
        let authority = Arc::new(TenantAuthority::new(TENANT, epoch(1), grant_policy(&s, Action::Read)).unwrap());
        let guard = GuardedRef::new(authority, State::new(s.clone(), 0, None).unwrap(), config(KEY)).unwrap();
        let wire = ad(s.clone(), KEY, 1).to_wire(b"bogus").unwrap();
        assert_eq!(guard.accept(&session(1), &wire), Err(Rejected));
        let mut foreign = session(1);
        foreign.tenant = [7; 32];
        assert_eq!(guard.accept(&foreign, &wire), Err(Rejected));
        let mut wrong_principal = session(1);
        wrong_principal.access.principal = Principal::Agent(PrincipalId::new("alice").unwrap());
        assert_eq!(guard.accept(&wrong_principal, &wire), Err(Rejected));
        for foreign in [
            Scope::new([9; 32], [2; 32], "alice".into(), "heads/main".into()).unwrap(),
            Scope::new([1; 32], [9; 32], "alice".into(), "heads/main".into()).unwrap(),
            Scope::new([1; 32], [2; 32], "mallory".into(), "heads/main".into()).unwrap(),
            Scope::new([1; 32], [2; 32], "alice".into(), "heads/other".into()).unwrap(),
        ] {
            assert_eq!(guard.accept(&session(1), &ad(foreign, KEY, 1).to_wire(b"bogus").unwrap()), Err(Rejected));
        }
        let v1 = Advertisement::new(s, ACTOR.into(), KEY.into(), 1, None, Some([3; 64])).unwrap();
        assert_eq!(guard.accept(&session(1), &v1.to_wire(b"bogus").unwrap()), Err(Rejected));
        assert_eq!(guard.checkpoint.lock().unwrap().sequence(), 0);
    }

    #[test]
    fn v2_binding_round_trip_and_canonical_encoding() {
        let a = ad(scope(), KEY, 41);
        let wire = a.to_wire(b"test-only opaque signature").unwrap();
        let (decoded, signature) = signed_refs::decode_wire(&wire).unwrap();
        assert_eq!(a, decoded);
        assert_eq!(decoded.to_wire(signature).unwrap(), wire);
        assert_eq!(decoded.policy_binding().unwrap().generation(), epoch(41));
        assert_eq!(decoded.policy_binding().unwrap().tenant(), &TENANT);
        for n in 0..wire.len() {
            assert!(signed_refs::decode_wire(&wire[..n]).is_err());
        }
        let mut extra = wire;
        extra.push(0);
        assert!(signed_refs::decode_wire(&extra).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn real_signatures_revocation_regrant_and_replay_fail_closed() {
        use crate::signed_refs::sign_ssh_advertisement;
        use std::{path::Path, process::Command};
        let program = Path::new("/usr/bin/ssh-keygen");
        let temp = tempfile::tempdir().unwrap();
        let key = temp.path().join("key");
        let other = temp.path().join("other");
        let allowed = temp.path().join("allowed_signers");
        for p in [&key, &other] {
            assert!(Command::new(program).args(["-q", "-t", "ed25519", "-N", "", "-f"])
                .arg(p).status().expect("OpenSSH test prerequisite").success());
        }
        let pubkey = std::fs::read_to_string(key.with_extension("pub")).unwrap();
        let otherkey = std::fs::read_to_string(other.with_extension("pub")).unwrap();
        std::fs::write(&allowed, format!("{ACTOR} {pubkey}{ACTOR} {otherkey}")).unwrap();
        let output = Command::new(program).args(["-l", "-f"]).arg(key.with_extension("pub")).output().unwrap();
        assert!(output.status.success());
        let fingerprint = String::from_utf8(output.stdout).unwrap().split_whitespace().nth(1).unwrap().to_owned();

        let s = scope();
        let p = grant_policy(&s, Action::Publish);
        let authority = Arc::new(TenantAuthority::new(TENANT, epoch(1), p.clone()).unwrap());
        let mut trust = config(&fingerprint);
        trust.allowed_signers = allowed;
        let guard = GuardedRef::new(authority.clone(), State::new(s.clone(), 0, None).unwrap(), trust).unwrap();

        let old = ad(s.clone(), &fingerprint, 1);
        let old_wire = sign_ssh_advertisement(&old, program, &key).unwrap();
        // Correctly signed foreign scopes and foreign tenant are not routed
        // to another registry; even a valid key cannot cross this boundary.
        for foreign in [
            Scope::new([9; 32], [2; 32], "alice".into(), "heads/main".into()).unwrap(),
            Scope::new([1; 32], [9; 32], "alice".into(), "heads/main".into()).unwrap(),
            Scope::new([1; 32], [2; 32], "mallory".into(), "heads/main".into()).unwrap(),
        ] {
            let w = sign_ssh_advertisement(&ad(foreign, &fingerprint, 1), program, &key).unwrap();
            assert_eq!(guard.accept(&session(1), &w), Err(Rejected));
        }
        let tenant_ad = old.clone().bind_policy(PolicyBinding::new([9; 32], epoch(1)).unwrap());
        assert_eq!(guard.accept(&session(1), &sign_ssh_advertisement(&tenant_ad, program, &key).unwrap()), Err(Rejected));
        let wrong_key_wire = sign_ssh_advertisement(&old, program, &other).unwrap();
        assert_eq!(guard.accept(&session(1), &wrong_key_wire), Err(Rejected));
        assert_eq!(guard.checkpoint.lock().unwrap().sequence(), 0);

        // Fresh ACL generation AND fresh valid signature are required after
        // revocation/regrant, even for a proposal never previously accepted.
        assert_eq!(authority.replace(epoch(1), Policy::default()), Ok(epoch(2)));
        assert_eq!(guard.accept(&session(1), &old_wire), Err(Rejected));
        let revoked = sign_ssh_advertisement(&ad(s.clone(), &fingerprint, 2), program, &key).unwrap();
        assert_eq!(guard.accept(&session(2), &revoked), Err(Rejected));
        assert_eq!(authority.replace(epoch(2), p), Ok(epoch(3)));
        assert_eq!(guard.accept(&session(3), &old_wire), Err(Rejected));
        let (_, old_signature) = signed_refs::decode_wire(&old_wire).unwrap();
        let fresh = ad(s.clone(), &fingerprint, 3);
        // A malicious update to the epoch with the old signature must fail.
        assert_eq!(guard.accept(&session(3), &fresh.to_wire(old_signature).unwrap()), Err(Rejected));
        assert_eq!(guard.checkpoint.lock().unwrap().sequence(), 0);

        let fresh_wire = sign_ssh_advertisement(&fresh, program, &key).unwrap();
        assert_eq!(guard.accept(&session(3), &fresh_wire), Ok(ProposalReceipt { sequence: 1 }));
        assert_eq!(guard.accept(&session(3), &fresh_wire), Err(Rejected));
        assert_eq!(guard.checkpoint.lock().unwrap().target(), Some(&[3; 64]));

        // Both candidates are independently signed and expect the same
        // checkpoint. Exactly one may advance the volatile sequence.
        let candidate = |target| Advertisement::new(s.clone(), ACTOR.into(), fingerprint.clone(),
            2, Some([3; 64]), Some([target; 64])).unwrap()
            .bind_policy(PolicyBinding::new(TENANT, epoch(3)).unwrap());
        let a = sign_ssh_advertisement(&candidate(4), program, &key).unwrap();
        let b = sign_ssh_advertisement(&candidate(5), program, &key).unwrap();
        let (ra, rb) = std::thread::scope(|threads| {
            let one = threads.spawn(|| guard.accept(&session(3), &a));
            let two = threads.spawn(|| guard.accept(&session(3), &b));
            (one.join().unwrap(), two.join().unwrap())
        });
        match (ra, rb) {
            (Ok(ProposalReceipt { sequence: 2 }), Err(Rejected)) => {
                assert_eq!(guard.checkpoint.lock().unwrap().target(), Some(&[4; 64]));
            }
            (Err(Rejected), Ok(ProposalReceipt { sequence: 2 })) => {
                assert_eq!(guard.checkpoint.lock().unwrap().target(), Some(&[5; 64]));
            }
            result => panic!("invalid racing proposal result: {result:?}"),
        }
    }

    #[test]
    fn invalid_trusted_identity_makes_no_guard() {
        let guard = |trust: TrustConfig| {
            let authority = Arc::new(TenantAuthority::new(TENANT, epoch(1), Policy::default()).unwrap());
            GuardedRef::new(authority, State::new(scope(), 0, None).unwrap(), trust)
        };
        assert!(guard(config(KEY)).is_ok());
        assert!(guard(config("SHA256:abc")).is_err());
        let mut actor = config(KEY);
        actor.actor = "-user".into();
        // The text does not say which check failed.
        assert_eq!(guard(actor).err().unwrap().to_string(), "signed ref proposal rejected");
    }
}
