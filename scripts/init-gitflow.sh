#!/usr/bin/env bash
set -euo pipefail
git rev-parse --is-inside-work-tree >/dev/null
git show-ref --verify --quiet refs/remotes/origin/main
git show-ref --verify --quiet refs/remotes/origin/develop
for pair in branch.master:main branch.develop:develop prefix.feature:feature/ prefix.bugfix:bugfix/ prefix.release:release/ prefix.hotfix:hotfix/ prefix.support:support/ prefix.versiontag:v; do
  git config --local "gitflow.${pair%%:*}" "${pair#*:}"
done
echo "GitFlow configured: main (release), develop (integration)."
