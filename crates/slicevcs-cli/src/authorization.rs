//! Repository-level authorization, separate from content IDs and POSIX ACLs.
//!
//! This module is a policy foundation for a trusted service. It does not
//! authenticate a principal, protect a raw SliceFS store, or enforce policy
//! on the existing CLI or FUSE mount.
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::num::NonZeroU64;
use std::sync::RwLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidIdentity;
impl fmt::Display for InvalidIdentity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("invalid policy identity")
    }
}
impl std::error::Error for InvalidIdentity {}

// Identity strings are opaque canonical identifiers provided by the trusted
// identity/repository registry. They are not filesystem paths, display names,
// raw object hashes, ref names, glob patterns, or case-folded aliases.
macro_rules! identity {
    ($name:ident) => {
        #[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
        pub struct $name(String);
        impl $name {
            pub fn new(value: impl Into<String>) -> Result<Self, InvalidIdentity> {
                let value = value.into();
                if value.is_empty()
                    || value.len() > 128
                    || !value.as_bytes()[0].is_ascii_alphanumeric()
                    || !value.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
                {
                    return Err(InvalidIdentity);
                }
                Ok(Self(value))
            }
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }
    };
}
identity!(PrincipalId);
identity!(GroupId);
identity!(RepositoryId);
identity!(RootId);

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Principal {
    Human(PrincipalId),
    Service(PrincipalId),
    Agent(PrincipalId),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Subject {
    Principal(Principal),
    Group(GroupId),
}

/// Stable repository and root identities. Root names/tags or revision hashes
/// must be resolved by the server, not substituted for this identity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scope {
    pub repository: RepositoryId,
    pub root: RootId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Read,
    List,
    Write,
    Fork,
    Merge,
    Publish,
    Admin,
    Audit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    Allow,
    Deny,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    pub subject: Subject,
    pub scope: Scope,
    pub action: Action,
    pub effect: Effect,
}

/// Complete trusted policy input, including group membership. Clients must
/// never supply group membership or rules. All matching denies win; no
/// implication or wildcard makes Read, Write, Publish or Admin equivalent.
#[derive(Clone, Debug, Default)]
pub struct Policy {
    rules: Vec<Rule>,
    memberships: BTreeMap<Principal, BTreeSet<GroupId>>,
}

impl Policy {
    pub fn new(
        rules: impl IntoIterator<Item = Rule>,
        memberships: impl IntoIterator<Item = (Principal, GroupId)>,
    ) -> Self {
        let mut groups: BTreeMap<Principal, BTreeSet<GroupId>> = BTreeMap::new();
        for (principal, group) in memberships {
            groups.entry(principal).or_default().insert(group);
        }
        Self {
            rules: rules.into_iter().collect(),
            memberships: groups,
        }
    }

    fn allows(&self, principal: &Principal, scope: &Scope, action: Action) -> bool {
        let mut allowed = false;
        for rule in &self.rules {
            if &rule.scope != scope || rule.action != action {
                continue;
            }
            let matches = match &rule.subject {
                Subject::Principal(p) => principal == p,
                Subject::Group(group) => {
                    self.memberships.get(principal).is_some_and(|groups| groups.contains(group))
                }
            };
            if matches {
                match rule.effect {
                    Effect::Deny => return false,
                    Effect::Allow => allowed = true,
                }
            }
        }
        allowed
    }
}

/// Request context is constructed by trusted authentication middleware,
/// not deserialized from a client's claimed identity or policy epoch.
#[derive(Clone, Debug)]
pub struct AccessContext {
    pub principal: Principal,
    pub generation: NonZeroU64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthorizationError {
    Denied,
    StaleGeneration,
    Unavailable,
}
impl fmt::Display for AuthorizationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Do not disclose target or policy existence through an error message.
        f.write_str("access denied")
    }
}
impl std::error::Error for AuthorizationError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplaceError {
    StaleGeneration,
    GenerationExhausted,
    Unavailable,
}

#[derive(Debug)]
struct State {
    generation: NonZeroU64,
    policy: Policy,
}

/// Versioned policy authority in one trusted process. The initial epoch must
/// come from the authoritative control plane; this object itself provides no
/// persistent storage or distributed consensus.
pub struct PolicyStore {
    state: RwLock<State>,
}

impl PolicyStore {
    pub fn new(initial_generation: NonZeroU64, policy: Policy) -> Self {
        Self {
            state: RwLock::new(State {
                generation: initial_generation,
                policy,
            }),
        }
    }

    /// Trusted management-only replacement. No caller can move backwards or
    /// update an authority whose state changed since their expected generation.
    /// A policy change invalidates old request contexts, even if rules match.
    pub fn replace(
        &self,
        expected: NonZeroU64,
        policy: Policy,
    ) -> Result<NonZeroU64, ReplaceError> {
        let mut state = self.state.write().map_err(|_| ReplaceError::Unavailable)?;
        if state.generation != expected {
            return Err(ReplaceError::StaleGeneration);
        }
        let next = state
            .generation
            .checked_add(1)
            .ok_or(ReplaceError::GenerationExhausted)?;
        *state = State {
            generation: next,
            policy,
        };
        Ok(next)
    }

    /// Cheap preflight only; not a reusable grant. Mutations and disclosure
    /// must use a protected operation, not check once then act later.
    pub fn check(
        &self,
        context: &AccessContext,
        scope: &Scope,
        action: Action,
    ) -> Result<(), AuthorizationError> {
        self.with_authorized(context, scope, action, || ())
    }

    /// Perform a bounded synchronous protected operation while this authority
    /// holds its current policy read lock. A racing replacement is serialized
    /// with the operation. Do not block indefinitely or re-enter this store
    /// from the callback. Do not return an unchecked stream/handle/future:
    /// long-lived operations need fresh checks at their respective boundaries.
    ///
    /// This only serializes policy changes, not repository publication itself.
    /// The trusted caller still needs a transaction/CAS for reference updates.
    pub fn with_authorized<T>(
        &self,
        context: &AccessContext,
        scope: &Scope,
        action: Action,
        operation: impl FnOnce() -> T,
    ) -> Result<T, AuthorizationError> {
        let state = self
            .state
            .read()
            .map_err(|_| AuthorizationError::Unavailable)?;
        if state.generation != context.generation {
            return Err(AuthorizationError::StaleGeneration);
        }
        if !state.policy.allows(&context.principal, scope, action) {
            return Err(AuthorizationError::Denied);
        }
        let result = operation();
        // Explicitly keep the policy guard alive through the protected action.
        drop(state);
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn epoch(n: u64) -> NonZeroU64 {
        NonZeroU64::new(n).unwrap()
    }

    fn human(name: &str) -> Principal {
        Principal::Human(PrincipalId::new(name).unwrap())
    }

    fn scope(repo: &str, root: &str) -> Scope {
        Scope {
            repository: RepositoryId::new(repo).unwrap(),
            root: RootId::new(root).unwrap(),
        }
    }

    fn context(principal: Principal, generation: u64) -> AccessContext {
        AccessContext {
            principal,
            generation: epoch(generation),
        }
    }

    fn rule(subject: Subject, scope: &Scope, action: Action, effect: Effect) -> Rule {
        Rule {
            subject,
            scope: scope.clone(),
            action,
            effect,
        }
    }

    fn principal_rule(principal: &Principal, scope: &Scope, action: Action) -> Rule {
        rule(
            Subject::Principal(principal.clone()),
            scope,
            action,
            Effect::Allow,
        )
    }

    #[test]
    fn empty_policy_denies_all_actions() {
        let store = PolicyStore::new(epoch(1), Policy::default());
        let who = context(human("alice"), 1);
        let target = scope("repoA", "rootA");
        for action in [
            Action::Read,
            Action::List,
            Action::Write,
            Action::Fork,
            Action::Merge,
            Action::Publish,
            Action::Admin,
            Action::Audit,
        ] {
            assert_eq!(store.check(&who, &target, action), Err(AuthorizationError::Denied));
        }
    }

    #[test]
    fn exact_least_privilege_matrix_and_identity_kinds() {
        let a = human("alice");
        let b = Principal::Service(PrincipalId::new("alice").unwrap());
        let c = Principal::Agent(PrincipalId::new("alice").unwrap());
        let sa = scope("repoA", "rootA");
        let sb = scope("repoA", "rootB");
        let sc = scope("repoB", "rootA");
        let store = PolicyStore::new(
            epoch(1),
            Policy::new(
                [
                    principal_rule(&a, &sa, Action::Read),
                    principal_rule(&a, &sa, Action::List),
                    principal_rule(&b, &sa, Action::Write),
                    principal_rule(&c, &sb, Action::Publish),
                ],
                [],
            ),
        );
        let actions = [Action::Read, Action::List, Action::Write, Action::Publish];
        for (p, grants) in [
            (a, [true, true, false, false]),
            (b, [false, false, true, false]),
            (c.clone(), [false, false, false, false]),
        ] {
            let ctx = context(p, 1);
            for (action, allowed) in actions.into_iter().zip(grants) {
                assert_eq!(store.check(&ctx, &sa, action).is_ok(), allowed);
                assert_eq!(store.check(&ctx, &sc, action), Err(AuthorizationError::Denied));
            }
        }
        let agent = context(c, 1);
        assert!(store.check(&agent, &sb, Action::Publish).is_ok());
        assert_eq!(store.check(&agent, &sb, Action::Read), Err(AuthorizationError::Denied));
    }

    #[test]
    fn explicit_group_deny_overrides_direct_allow_and_reverse() {
        let p = human("alice");
        let g = GroupId::new("restricted").unwrap();
        let s = scope("repoA", "rootA");
        let direct = principal_rule(&p, &s, Action::Read);
        let deny = rule(Subject::Group(g.clone()), &s, Action::Read, Effect::Deny);
        let ctx = context(p.clone(), 7);
        for rules in [vec![direct.clone(), deny.clone()], vec![deny, direct]] {
            let store = PolicyStore::new(
                epoch(7),
                Policy::new(rules, [(p.clone(), g.clone())]),
            );
            assert_eq!(store.check(&ctx, &s, Action::Read), Err(AuthorizationError::Denied));
        }
        let store = PolicyStore::new(
            epoch(7),
            Policy::new(
                [
                    rule(Subject::Group(g.clone()), &s, Action::Read, Effect::Allow),
                    rule(Subject::Principal(p.clone()), &s, Action::Read, Effect::Deny),
                ],
                [(p, g)],
            ),
        );
        assert_eq!(store.check(&ctx, &s, Action::Read), Err(AuthorizationError::Denied));
    }

    #[test]
    fn revoked_membership_and_stale_commits_cannot_reauthorize() {
        let p = human("alice");
        let g = GroupId::new("reader").unwrap();
        let s = scope("repoA", "rootA");
        let grant = rule(Subject::Group(g.clone()), &s, Action::Read, Effect::Allow);
        let store = PolicyStore::new(
            epoch(17),
            Policy::new([grant.clone()], [(p.clone(), g)]),
        );
        let old_request = context(p.clone(), 17);
        assert!(store.check(&old_request, &s, Action::Read).is_ok());
        assert_eq!(store.replace(epoch(17), Policy::new([grant], [])), Ok(epoch(18)));
        // Same root identity, including a retained old revision, must still
        // be evaluated against current policy; no historical policy is passed.
        assert_eq!(store.check(&old_request, &s, Action::Read), Err(AuthorizationError::StaleGeneration));
        assert_eq!(store.check(&context(p, 18), &s, Action::Read), Err(AuthorizationError::Denied));
        assert_eq!(store.replace(epoch(17), Policy::default()), Err(ReplaceError::StaleGeneration));
    }

    #[test]
    fn deny_never_runs_operation_and_policy_cannot_change_during_callback() {
        let p = human("alice");
        let s = scope("repoA", "rootA");
        let store = PolicyStore::new(epoch(1), Policy::new([principal_rule(&p, &s, Action::Publish)], []));
        let ctx = context(p, 1);
        assert_eq!(store.with_authorized(&ctx, &s, Action::Write, || panic!("ran denied callback")),
            Err::<(), _>(AuthorizationError::Denied));
        let actual = store.with_authorized(&ctx, &s, Action::Publish, || {
            assert!(matches!(store.state.try_write(), Err(std::sync::TryLockError::WouldBlock)));
            42
        });
        assert_eq!(actual, Ok(42));
        assert_eq!(store.replace(epoch(1), Policy::default()), Ok(epoch(2)));
        assert_eq!(store.with_authorized(&ctx, &s, Action::Publish, || panic!("ran stale callback")),
            Err::<(), _>(AuthorizationError::StaleGeneration));
    }

    #[test]
    fn admin_not_implicit_and_generation_overflow_fails_closed() {
        let p = human("alice");
        let s = scope("repoA", "rootA");
        let store = PolicyStore::new(epoch(u64::MAX), Policy::new([principal_rule(&p, &s, Action::Admin)], []));
        let ctx = context(p, u64::MAX);
        assert!(store.check(&ctx, &s, Action::Admin).is_ok());
        assert_eq!(store.check(&ctx, &s, Action::Audit), Err(AuthorizationError::Denied));
        assert_eq!(store.check(&ctx, &s, Action::Publish), Err(AuthorizationError::Denied));
        assert_eq!(store.replace(epoch(u64::MAX), Policy::default()), Err(ReplaceError::GenerationExhausted));
        // Unsuccessful replacement never silently becomes a default allow.
        assert_eq!(store.check(&ctx, &s, Action::Read), Err(AuthorizationError::Denied));
    }

    #[test]
    fn poisoned_authority_fails_closed() {
        let store = PolicyStore::new(epoch(1), Policy::default());
        let _ = std::panic::catch_unwind(|| {
            let _guard = store.state.write().unwrap();
            panic!("simulate authority failure");
        });
        assert_eq!(store.check(&context(human("alice"), 1), &scope("r", "t"), Action::Read),
                   Err(AuthorizationError::Unavailable));
        assert_eq!(store.replace(epoch(1), Policy::default()), Err(ReplaceError::Unavailable));
    }

    #[test]
    fn rejects_paths_ambiguous_ids_and_wildcards_without_normalization() {
        for bad in ["", ".", "..", "../repo", "root/a", "root\\a", "a b", "a*", "-a", "é", "a\0b"] {
            assert!(RootId::new(bad).is_err());
            assert!(RepositoryId::new(bad).is_err());
            assert!(PrincipalId::new(bad).is_err());
        }
        assert!(GroupId::new("a".repeat(129)).is_err());
        assert_ne!(RootId::new("RootA").unwrap(), RootId::new("rootA").unwrap());
        assert_eq!(RootId::new("r_1-2").unwrap().as_str(), "r_1-2");
    }

    #[test]
    fn error_text_does_not_tell_the_reason() {
        for error in [AuthorizationError::Denied, AuthorizationError::StaleGeneration, AuthorizationError::Unavailable] {
            assert_eq!(error.to_string(), "access denied");
        }
        assert_eq!(RootId::new("../secret").unwrap_err().to_string(), "invalid policy identity");
    }
}
