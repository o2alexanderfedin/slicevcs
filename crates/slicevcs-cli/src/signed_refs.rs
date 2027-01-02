//! Protocol building block for authenticated ref exchange.
//!
//! Verification produces an immutable proposed transition, never a published ref.
//! See docs/design/signed-ref-advertisements.md for trust and durability boundaries.
use jj_core::signing::{SigStatus, SigningBackend};
use jj_lib::ssh_signing::SshBackend;
use std::num::NonZeroU64;
use std::path::Path;

const DOMAIN: &[u8] = b"SliceVCS/ref-advertisement/v1\0";
const POLICY_DOMAIN: &[u8] = b"SliceVCS/ref-advertisement/v2\0";
const ID_BYTES: usize = 32;
const COMMIT_BYTES: usize = 64;
const MAX_NAME: usize = 256;
const MAX_NAMESPACE: usize = 64;
const MAX_ACTOR: usize = 128;
const MAX_SIGNATURE: usize = 4096;
const MAX_WIRE: usize = 8192;

/// Stable identifiers allocated by a trusted repository/root registry, not a
/// mutable ref name and not a content hash used as an access capability.
pub type Identity = [u8; ID_BYTES];
/// Native 64-byte commit ID. The caller still validates the target's closure.
pub type CommitId = [u8; COMMIT_BYTES];

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Error {
    TooLarge,
    InvalidEncoding,
    InvalidIdentity,
    InvalidName,
    InvalidSequence,
    InvalidTransition,
    ScopeMismatch,
    Unauthorized,
    BadSignature,
    StaleSequence,
    StaleTarget,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Ref advertisement rejected: {self:?}")
    }
}

impl std::error::Error for Error {}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Scope {
    repository: Identity,
    root: Identity,
    namespace: String,
    name: String,
}

impl Scope {
    pub fn new(repository: Identity, root: Identity, namespace: String, name: String) -> Result<Self, Error> {
        if repository == [0; ID_BYTES] || root == [0; ID_BYTES] {
            return Err(Error::InvalidIdentity);
        }
        if namespace.len() > MAX_NAMESPACE || !segment(&namespace)
            || name.is_empty() || name.len() > MAX_NAME || !name.split('/').all(segment)
        {
            return Err(Error::InvalidName);
        }
        Ok(Self { repository, root, namespace, name })
    }

    pub fn repository(&self) -> &Identity { &self.repository }
    pub fn root(&self) -> &Identity { &self.root }
    pub fn namespace(&self) -> &str { &self.namespace }
    pub fn name(&self) -> &str { &self.name }
}

// Conservative ASCII grammar for v1. No empty, dot or parent segments, lock
// names, controls, slashes (inside a component), or Unicode aliases.
fn segment(s: &str) -> bool {
    s.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
        && s.as_bytes().last().is_some_and(u8::is_ascii_alphanumeric)
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        && !s.contains("..") && !s.ends_with(".lock")
}

fn actor_name(s: &str) -> bool {
    s.len() <= MAX_ACTOR
        && s.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'@'))
}

fn fingerprint(s: &str) -> bool {
    // OpenSSH's unpadded Base64 SHA-256 fingerprint. Require canonical final
    // symbol (32 bytes encodes to 43 symbols, the low two bits are zero).
    let Some(hash) = s.strip_prefix("SHA256:") else { return false; };
    hash.len() == 43
        && hash.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/'))
        && hash.as_bytes().last().is_some_and(|b| b"AEIMQUYcgkosw048".contains(b))
}

/// V2 binds a proposal to a tenant and policy generation in its signature.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PolicyBinding {
    tenant: Identity,
    generation: NonZeroU64,
}
impl PolicyBinding {
    pub fn new(tenant: Identity, generation: NonZeroU64) -> Result<Self, Error> {
        if tenant == [0; ID_BYTES] { return Err(Error::InvalidIdentity); }
        Ok(Self { tenant, generation })
    }
    pub fn tenant(&self) -> &Identity { &self.tenant }
    pub fn generation(&self) -> NonZeroU64 { self.generation }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Advertisement {
    policy: Option<PolicyBinding>,
    scope: Scope,
    actor: String,
    key: String,
    sequence: u64,
    expected: Option<CommitId>,
    target: Option<CommitId>,
}

impl Advertisement {
    pub fn new(
        scope: Scope,
        actor: String,
        key: String,
        sequence: u64,
        expected: Option<CommitId>,
        target: Option<CommitId>,
    ) -> Result<Self, Error> {
        if !actor_name(&actor) || !fingerprint(&key) {
            return Err(Error::InvalidIdentity);
        }
        if sequence == 0 {
            return Err(Error::InvalidSequence);
        }
        if expected == target {
            return Err(Error::InvalidTransition);
        }
        Ok(Self { policy: None, scope, actor, key, sequence, expected, target })
    }

    /// Construct a V2 proposal. The guard still checks the signed binding
    /// against trusted authentication, policy authority, and routing data.
    pub fn bind_policy(mut self, binding: PolicyBinding) -> Self {
        self.policy = Some(binding);
        self
    }

    pub fn policy_binding(&self) -> Option<&PolicyBinding> { self.policy.as_ref() }

    // Canonical signing input. Fixed order, big-endian lengths/sequence,
    // fixed-width identifiers and strictly encoded optional commits.
    pub fn signing_bytes(&self) -> Vec<u8> {
        let mut out = if self.policy.is_some() { POLICY_DOMAIN.to_vec() } else { DOMAIN.to_vec() };
        if let Some(binding) = &self.policy {
            out.extend_from_slice(&binding.tenant);
            out.extend_from_slice(&binding.generation.get().to_be_bytes());
        }
        out.extend_from_slice(&self.scope.repository);
        out.extend_from_slice(&self.scope.root);
        write_string(&mut out, &self.scope.namespace);
        write_string(&mut out, &self.scope.name);
        write_string(&mut out, &self.actor);
        write_string(&mut out, &self.key);
        out.extend_from_slice(&self.sequence.to_be_bytes());
        write_commit(&mut out, self.expected.as_ref());
        write_commit(&mut out, self.target.as_ref());
        out
    }

    /// Append a detached OpenSSH signature. An envelope is not trusted until
    /// verify_ssh_transition succeeds with separately configured trust.
    pub fn to_wire(&self, signature: &[u8]) -> Result<Vec<u8>, Error> {
        if signature.is_empty() || signature.len() > MAX_SIGNATURE {
            return Err(Error::InvalidEncoding);
        }
        let mut out = self.signing_bytes();
        out.extend_from_slice(&(signature.len() as u16).to_be_bytes());
        out.extend_from_slice(signature);
        if out.len() > MAX_WIRE { return Err(Error::TooLarge); }
        Ok(out)
    }

    pub fn scope(&self) -> &Scope { &self.scope }
    pub fn sequence(&self) -> u64 { self.sequence }
    pub fn target(&self) -> Option<&CommitId> { self.target.as_ref() }
    pub fn expected(&self) -> Option<&CommitId> { self.expected.as_ref() }
    pub fn actor(&self) -> &str { &self.actor }
    pub fn key(&self) -> &str { &self.key }
}

fn write_string(out: &mut Vec<u8>, s: &str) {
    out.extend_from_slice(&(s.len() as u16).to_be_bytes());
    out.extend_from_slice(s.as_bytes());
}

fn write_commit(out: &mut Vec<u8>, id: Option<&CommitId>) {
    match id {
        Some(id) => { out.push(1); out.extend_from_slice(id); }
        None => out.push(0),
    }
}

struct Reader<'a> {
    input: &'a [u8],
    position: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        let end = self.position.checked_add(n).ok_or(Error::InvalidEncoding)?;
        let bytes = self.input.get(self.position..end).ok_or(Error::InvalidEncoding)?;
        self.position = end;
        Ok(bytes)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        self.take(N)?.try_into().map_err(|_| Error::InvalidEncoding)
    }

    fn u16(&mut self) -> Result<usize, Error> {
        Ok(usize::from(u16::from_be_bytes(self.array()?)))
    }

    fn string(&mut self, max: usize) -> Result<String, Error> {
        let n = self.u16()?;
        if n == 0 || n > max { return Err(Error::InvalidEncoding); }
        let s = std::str::from_utf8(self.take(n)?).map_err(|_| Error::InvalidEncoding)?;
        Ok(s.to_owned())
    }

    fn commit(&mut self) -> Result<Option<CommitId>, Error> {
        match self.take(1)?[0] {
            0 => Ok(None),
            1 => Ok(Some(self.array()?)),
            _ => Err(Error::InvalidEncoding),
        }
    }
}

/// Structural, bounded decoding only: the returned advertisement and signature
/// are untrusted. There is no alternate encoding or ignored trailing data.
pub fn decode_wire(input: &[u8]) -> Result<(Advertisement, &[u8]), Error> {
    if input.len() > MAX_WIRE { return Err(Error::TooLarge); }
    let mut read = Reader { input, position: 0 };
    let domain = read.take(DOMAIN.len())?;
    let policy = if domain == POLICY_DOMAIN {
        let tenant = read.array()?;
        let generation = NonZeroU64::new(u64::from_be_bytes(read.array()?)).ok_or(Error::InvalidSequence)?;
        Some(PolicyBinding::new(tenant, generation)?)
    } else if domain == DOMAIN {
        None
    } else {
        return Err(Error::InvalidEncoding);
    };
    let repository = read.array()?;
    let root = read.array()?;
    let namespace = read.string(MAX_NAMESPACE)?;
    let name = read.string(MAX_NAME)?;
    let actor = read.string(MAX_ACTOR)?;
    let key = read.string(50)?;
    let sequence = u64::from_be_bytes(read.array()?);
    let expected = read.commit()?;
    let target = read.commit()?;
    let scope = Scope::new(repository, root, namespace, name)?;
    let mut ad = Advertisement::new(scope, actor, key, sequence, expected, target)?;
    ad.policy = policy;
    if ad.signing_bytes().as_slice() != &input[..read.position] {
        return Err(Error::InvalidEncoding);
    }
    let n = read.u16()?;
    if n == 0 || n > MAX_SIGNATURE { return Err(Error::InvalidEncoding); }
    let signature = read.take(n)?;
    if read.position != input.len() { return Err(Error::InvalidEncoding); }
    Ok((ad, signature))
}

/// Trusted current state for one scope, including a retained tombstone if the
/// last transition deleted the ref. Never reset sequence on name recreation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct State {
    scope: Scope,
    sequence: u64,
    target: Option<CommitId>,
}

impl State {
    pub fn new(scope: Scope, sequence: u64, target: Option<CommitId>) -> Result<Self, Error> {
        if sequence == 0 && target.is_some() { return Err(Error::InvalidSequence); }
        Ok(Self { scope, sequence, target })
    }
    pub fn scope(&self) -> &Scope { &self.scope }
    pub fn sequence(&self) -> u64 { self.sequence }
    pub fn target(&self) -> Option<&CommitId> { self.target.as_ref() }
}

/// Locally configured authorization for one exact scope, actor, and key.
/// This is an explicit grant, not a credential supplied by an incoming peer.
pub struct TrustedGrant {
    scope: Scope,
    actor: String,
    key: String,
}

impl TrustedGrant {
    pub fn new(scope: Scope, actor: String, key: String) -> Result<Self, Error> {
        if !actor_name(&actor) || !fingerprint(&key) { return Err(Error::InvalidIdentity); }
        Ok(Self { scope, actor, key })
    }
}

/// A verified *proposal*, not authorization to retrieve arbitrary chunks or a
/// completed publication. Consume only inside a durable conditional commit.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerifiedTransition {
    advertisement: Advertisement,
    previous: State,
    next: State,
}
impl VerifiedTransition {
    pub fn advertisement(&self) -> &Advertisement { &self.advertisement }
    pub fn previous(&self) -> &State { &self.previous }
    pub fn next(&self) -> &State { &self.next }
}

fn verify_with(
    input: &[u8],
    trusted: &TrustedGrant,
    current: &State,
    authenticate: impl FnOnce(&Advertisement, &[u8]) -> Result<(), Error>,
) -> Result<VerifiedTransition, Error> {
    let (ad, sig) = decode_wire(input)?;
    if ad.scope != trusted.scope || ad.scope != current.scope { return Err(Error::ScopeMismatch); }
    if ad.actor != trusted.actor || ad.key != trusted.key { return Err(Error::Unauthorized); }
    // Authenticate before checking the publication state, so a forged grant
    // cannot use stale-target responses as a ref-state oracle.
    authenticate(&ad, sig)?;
    if current.sequence.checked_add(1) != Some(ad.sequence) { return Err(Error::StaleSequence); }
    if current.target != ad.expected { return Err(Error::StaleTarget); }
    let next = State::new(ad.scope.clone(), ad.sequence, ad.target)?;
    Ok(VerifiedTransition { advertisement: ad, previous: current.clone(), next })
}

/// Sign an advertisement with the pinned Jujutsu/OpenSSH backend. Executable
/// and key paths are local trusted configuration, not peer-controlled data.
/// The receiving verifier independently checks that the real signing key is
/// the claimed and trusted fingerprint.
pub fn sign_ssh_advertisement(
    advertisement: &Advertisement,
    ssh_keygen: &Path,
    key_file: &Path,
) -> Result<Vec<u8>, Error> {
    if !ssh_keygen.is_absolute() || !key_file.is_absolute() {
        return Err(Error::Unauthorized);
    }
    let backend = SshBackend::new(
        ssh_keygen.as_os_str().to_owned(),
        None,
        None,
        Some(key_file.as_os_str().to_owned()),
    );
    let signature = backend.sign(&advertisement.signing_bytes(), None).map_err(|_| Error::BadSignature)?;
    advertisement.to_wire(&signature)
}

/// Verify with the pinned Jujutsu/OpenSSH signing backend (not the Jujutsu
/// commit-ID keyed verification cache). Paths and grant must originate from
/// trusted local server configuration; never take any from the wire.
///
/// A separate trusted allowed_signers file and an optional revocation list
/// constrain OpenSSH. Only Good with the exact trusted actor and fingerprint
/// succeeds; Unknown, Bad, backend errors and absent identity all fail closed.
/// This does not yet implement durable publication, closure or ACL enforcement.
pub fn verify_ssh_transition(
    input: &[u8],
    trusted: &TrustedGrant,
    current: &State,
    ssh_keygen: &Path,
    allowed_signers: &Path,
    revocation_list: Option<&Path>,
) -> Result<VerifiedTransition, Error> {
    // Ref verifier uses a fixed executable from trusted config, not PATH.
    if !ssh_keygen.is_absolute() || !allowed_signers.is_absolute()
        || revocation_list.is_some_and(|p| !p.is_absolute())
    {
        return Err(Error::Unauthorized);
    }
    let backend = SshBackend::new(
        ssh_keygen.as_os_str().to_owned(),
        Some(allowed_signers.as_os_str().to_owned()),
        revocation_list.map(|p| p.as_os_str().to_owned()),
        None,
    );
    verify_with(input, trusted, current, |ad, signature| {
        if !backend.can_read(signature) { return Err(Error::BadSignature); }
        let check = backend.verify(&ad.signing_bytes(), signature).map_err(|_| Error::BadSignature)?;
        if check.status != SigStatus::Good
            || check.key.as_deref() != Some(trusted.key.as_str())
            || check.display.as_deref() != Some(trusted.actor.as_str())
        {
            return Err(Error::BadSignature);
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ACTOR: &str = "alice@example.invalid";
    const KEY: &str = "SHA256:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

    fn scope() -> Scope {
        Scope::new([1; 32], [2; 32], "alice".into(), "heads/main".into()).unwrap()
    }

    fn ad(scope: Scope, sequence: u64, expected: Option<CommitId>, target: Option<CommitId>) -> Advertisement {
        Advertisement::new(scope, ACTOR.into(), KEY.into(), sequence, expected, target).unwrap()
    }

    #[test]
    fn canonical_wire_roundtrip_and_every_truncation() {
        let original = ad(scope(), 1, None, Some([3; 64]));
        let wire = original.to_wire(b"test-only opaque signature").unwrap();
        let (decoded, sig) = decode_wire(&wire).unwrap();
        assert_eq!(decoded, original);
        assert_eq!(sig, b"test-only opaque signature");
        assert_eq!(decoded.to_wire(sig).unwrap(), wire);
        // Golden prefix fixes the exact domain, identities, lengths and order.
        let prefix = [
            DOMAIN,
            &[1; 32],
            &[2; 32],
            &[0, 5],
            b"alice",
            &[0, 10],
            b"heads/main",
            &[0, 21],
            ACTOR.as_bytes(),
        ].concat();
        assert!(wire.starts_with(&prefix));
        for n in 0..wire.len() {
            assert!(decode_wire(&wire[..n]).is_err(), "accepted prefix {n}");
        }
        let mut extra = wire.clone();
        extra.push(0);
        assert_eq!(decode_wire(&extra), Err(Error::InvalidEncoding));
        assert_eq!(decode_wire(&vec![0; MAX_WIRE + 1]), Err(Error::TooLarge));
        let mut wrong_domain = wire.clone();
        wrong_domain[0] ^= 1;
        assert_eq!(decode_wire(&wrong_domain), Err(Error::InvalidEncoding));
        let mut wrong_optional = wire.clone();
        let optional_offset = original.signing_bytes().len() - COMMIT_BYTES - 2;
        wrong_optional[optional_offset] = 2;
        assert_eq!(decode_wire(&wrong_optional), Err(Error::InvalidEncoding));
        assert_eq!(original.to_wire(&[]), Err(Error::InvalidEncoding));
        assert!(original.to_wire(&vec![0; MAX_SIGNATURE + 1]).is_err());
    }

    #[test]
    fn strict_scope_actor_fingerprint_and_transition_validation() {
        for name in ["", "/main", "a//b", "../main", "a/./b", "bad.lock", "a\\b", "bad\n", "é"] {
            assert_eq!(
                Scope::new([1; 32], [2; 32], "alice".into(), name.into()),
                Err(Error::InvalidName),
                "{name:?}"
            );
        }
        assert_eq!(
            Scope::new([0; 32], [2; 32], "alice".into(), "heads/main".into()),
            Err(Error::InvalidIdentity)
        );
        assert!(Advertisement::new(scope(), "-user".into(), KEY.into(), 1, None, Some([3; 64])).is_err());
        assert!(Advertisement::new(scope(), ACTOR.into(), "SHA256:abc".into(), 1, None, Some([3; 64])).is_err());
        assert_eq!(Advertisement::new(scope(), ACTOR.into(), KEY.into(), 0, None, Some([3; 64])), Err(Error::InvalidSequence));
        assert_eq!(Advertisement::new(scope(), ACTOR.into(), KEY.into(), 1, None, None), Err(Error::InvalidTransition));
        assert_eq!(Advertisement::new(scope(), ACTOR.into(), KEY.into(), 1, Some([3; 64]), Some([3; 64])), Err(Error::InvalidTransition));
    }

    #[test]
    fn transition_checks_without_invoking_crypto() {
        // This test isolates the transition rules with an explicitly test-only
        // authenticator. No public API bypasses OpenSSH verification.
        let s = scope();
        let grant = TrustedGrant::new(s.clone(), ACTOR.into(), KEY.into()).unwrap();
        let zero = State::new(s.clone(), 0, None).unwrap();
        let first = ad(s.clone(), 1, None, Some([3; 64])).to_wire(b"test").unwrap();
        assert_eq!(verify_with(&first, &grant, &zero, |_, _| Err(Error::BadSignature)), Err(Error::BadSignature));
        let accepted = verify_with(&first, &grant, &zero, |_, _| Ok(())).unwrap();
        assert_eq!(accepted.previous(), &zero);
        let one = accepted.next().clone();
        assert_eq!(one.target(), Some(&[3; 64]));
        assert_eq!(verify_with(&first, &grant, &one, |_, _| Ok(())), Err(Error::StaleSequence));
        let gap = ad(s.clone(), 3, Some([3; 64]), Some([4; 64])).to_wire(b"test").unwrap();
        assert_eq!(verify_with(&gap, &grant, &one, |_, _| Ok(())), Err(Error::StaleSequence));
        let stale = ad(s.clone(), 2, Some([5; 64]), Some([4; 64])).to_wire(b"test").unwrap();
        assert_eq!(verify_with(&stale, &grant, &one, |_, _| Ok(())), Err(Error::StaleTarget));
        let foreign_scope = Scope::new([9; 32], [2; 32], "alice".into(), "heads/main".into()).unwrap();
        let foreign = ad(foreign_scope, 2, Some([3; 64]), Some([4; 64])).to_wire(b"test").unwrap();
        assert_eq!(verify_with(&foreign, &grant, &one, |_, _| panic!("untrusted scope reached verifier")), Err(Error::ScopeMismatch));
        let delete = ad(s.clone(), 2, Some([3; 64]), None).to_wire(b"test").unwrap();
        let tombstone = verify_with(&delete, &grant, &one, |_, _| Ok(())).unwrap().next().clone();
        assert_eq!(tombstone.sequence(), 2);
        assert_eq!(tombstone.target(), None);
        assert_eq!(verify_with(&first, &grant, &tombstone, |_, _| Ok(())), Err(Error::StaleSequence));
        let recreate = ad(s.clone(), 3, None, Some([4; 64])).to_wire(b"test").unwrap();
        assert_eq!(verify_with(&recreate, &grant, &tombstone, |_, _| Ok(())).unwrap().next().target(), Some(&[4; 64]));
        let max = State::new(s.clone(), u64::MAX, None).unwrap();
        assert_eq!(verify_with(&recreate, &grant, &max, |_, _| Ok(())), Err(Error::StaleSequence));
    }

    #[cfg(unix)]
    #[test]
    fn real_openssh_signature_verification() {
        use std::process::Command;

        let program = Path::new("/usr/bin/ssh-keygen");
        let temp = tempfile::tempdir().unwrap();
        let key = temp.path().join("identity");
        let other = temp.path().join("other");
        let allowed = temp.path().join("allowed_signers");
        let revoked = temp.path().join("revoked");
        // Fresh, unencrypted test-only keys. Never request or use real keys.
        for path in [&key, &other] {
            assert!(Command::new(program).args(["-q", "-t", "ed25519", "-N", "", "-f"])
                .arg(path).status().expect("OpenSSH ssh-keygen required for signing tests").success());
        }
        let pubkey = std::fs::read_to_string(key.with_extension("pub")).unwrap();
        let pubother = std::fs::read_to_string(other.with_extension("pub")).unwrap();
        std::fs::write(&allowed, format!("{ACTOR} {pubkey}{ACTOR} {pubother}")).unwrap();
        std::fs::write(&revoked, &pubkey).unwrap();
        let output = Command::new(program).args(["-l", "-f"]).arg(key.with_extension("pub")).output().unwrap();
        assert!(output.status.success());
        let fingerprint = String::from_utf8(output.stdout).unwrap().split_whitespace().nth(1).unwrap().to_owned();
        let scope = scope();
        let grant = TrustedGrant::new(scope.clone(), ACTOR.into(), fingerprint.clone()).unwrap();
        let current = State::new(scope.clone(), 0, None).unwrap();
        let ad = Advertisement::new(scope.clone(), ACTOR.into(), fingerprint.clone(), 1, None, Some([3; 64])).unwrap();
        let wire = sign_ssh_advertisement(&ad, program, &key).unwrap();
        let (_, signature) = decode_wire(&wire).unwrap();
        let verify = |wire: &[u8]| verify_ssh_transition(wire, &grant, &current, program, &allowed, None);
        let accepted = verify(&wire).unwrap();
        assert_eq!(accepted.next().target(), Some(&[3; 64]));
        assert_eq!(accepted.advertisement(), &ad);

        // Every signed identity, scope and state field is inside the domain.
        let tampered = Advertisement::new(scope.clone(), ACTOR.into(), fingerprint.clone(), 1, None, Some([4; 64])).unwrap();
        assert_eq!(verify(&tampered.to_wire(signature).unwrap()), Err(Error::BadSignature));
        // The other key is in the allowed-signers file under the same actor;
        // the independently trusted fingerprint must still reject it.
        let wrong_wire = sign_ssh_advertisement(&ad, program, &other).unwrap();
        assert_eq!(verify(&wrong_wire), Err(Error::BadSignature));
        assert_eq!(verify_ssh_transition(&wire, &grant, &current, program, &allowed, Some(&revoked)), Err(Error::BadSignature));
        let unknown = temp.path().join("unknown_signers");
        std::fs::write(&unknown, format!("{ACTOR} {pubother}")).unwrap();
        assert_eq!(verify_ssh_transition(&wire, &grant, &current, program, &unknown, None), Err(Error::BadSignature));
        assert_eq!(verify(&ad.to_wire(b"invalid signature").unwrap()), Err(Error::BadSignature));
    }

    #[test]
    fn relative_trust_paths_are_refused() {
        // A relative path would depend on the current directory of the process.
        let program = Path::new("/usr/bin/ssh-keygen");
        let absolute = Path::new("/nonexistent/test-only");
        let relative = Path::new("test-only");
        let proposal = ad(scope(), 1, None, Some([3; 64]));
        assert_eq!(proposal.target(), Some(&[3; 64]));
        for (ssh, key) in [(relative, absolute), (program, relative)] {
            assert_eq!(sign_ssh_advertisement(&proposal, ssh, key), Err(Error::Unauthorized));
        }
        let wire = proposal.to_wire(b"test").unwrap();
        let grant = TrustedGrant::new(scope(), ACTOR.into(), KEY.into()).unwrap();
        let current = State::new(scope(), 0, None).unwrap();
        for (ssh, allowed, revoked) in [
            (relative, absolute, None), (program, relative, None), (program, absolute, Some(relative)),
        ] {
            assert_eq!(verify_ssh_transition(&wire, &grant, &current, ssh, allowed, revoked), Err(Error::Unauthorized));
        }
        assert_eq!(Error::StaleTarget.to_string(), "Ref advertisement rejected: StaleTarget");
    }
}
