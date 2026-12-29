# Repository workflow

- Use GitFlow. Create changes from `develop` on a scoped feature, fix, docs
  or experiment branch; open pull requests to `develop`.
- Only release and hotfix branches target `main`; merge release/hotfix
  history back into `develop`.
- No direct commits, force pushes or deletion of protected branches.
- Do not bypass the GitFlow route check or product verification gates.
- Preserve private project scope and use the owner's Mac Pro dispatcher for
  heavy builds and workload tests.
- See [CONTRIBUTING.md](CONTRIBUTING.md).
