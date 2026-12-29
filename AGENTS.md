# Repository workflow

- Use GitFlow. Create changes from `develop` on a scoped feature, fix, docs
  or experiment branch; open pull requests to `develop`.
- Only release and hotfix branches target `main`; merge release/hotfix
  history back into `develop`.
- No direct commits, force pushes or deletion of protected branches.
- Do not bypass the GitFlow route check or product verification gates.
- Keep credentials, internal infrastructure logs and employer data out of the
  repository. Use an approved isolated runner for heavy builds and tests.
- See [CONTRIBUTING.md](CONTRIBUTING.md).
