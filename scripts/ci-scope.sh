#!/bin/sh
# managed by dendrite — regenerate with `dendrite soma prepare`; do not edit by hand.
# Decides whether a change needs the heavy verification steps (build, lint, tests, coverage, quality gates).
# Writes code=true|false to $GITHUB_OUTPUT. It is false only for a pull request whose changed files are all
# documentation (*.md, LICENSE*), and none of them was deleted or renamed (a deleted README or CHANGELOG is
# something the structure gate must see). Anything else, a push, a schedule, a manual run, a failed fetch, an
# empty diff, is code=true, so a doubt always runs everything.
#
# Jobs still start and still report, so a required check is never left waiting; they skip their heavy steps
# with `if: steps.scope.outputs.code == 'true'`. Comment-only source changes are not skipped on purpose: doc
# comments are doctests and feed the missing-docs and test gates.
#
# Environment: GITHUB_EVENT_NAME, GITHUB_OUTPUT (set by Actions) and BASE_SHA (the pull request's base commit).
set -eu

out="${GITHUB_OUTPUT:-/dev/stdout}"
say() { echo "code=$1" >> "$out"; echo "ci-scope: code=$1 ($2)"; }

[ "${GITHUB_EVENT_NAME:-}" = pull_request ] || { say true "not a pull request"; exit 0; }
base="${BASE_SHA:-}"
[ -n "$base" ] || { say true "no base commit"; exit 0; }
git fetch --no-tags --depth=1 origin "$base" > /dev/null 2>&1 || { say true "cannot fetch the base commit"; exit 0; }
changes=$(git diff --name-status "$base" HEAD) || { say true "cannot diff against the base commit"; exit 0; }
[ -n "$changes" ] || { say true "empty diff"; exit 0; }

reason=$(mktemp); trap 'rm -f "$reason"' EXIT
# status<TAB>path (renames and copies carry two paths and a status other than A or M, so they count as code).
printf '%s\n' "$changes" | while IFS="$(printf '\t')" read -r status path _rest; do
  case "$status" in A | M) ;; *) echo "code: $status $path"; exit 1 ;; esac
  case "$path" in *.md | LICENSE | LICENSE-* | LICENSE.*) ;; *) echo "code: $path"; exit 1 ;; esac
done > "$reason" 2>&1 && say false "documentation only" || say true "$(head -1 "$reason")"
