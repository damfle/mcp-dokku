#!/usr/bin/env bash
set -euo pipefail

base="${1:-}"
head="${2:-HEAD}"

if [[ -z "$base" || "$base" == "0000000000000000000000000000000000000000" ]]; then
  if git rev-parse HEAD^ >/dev/null 2>&1; then
    base="$(git rev-parse HEAD^)"
  else
    base=""
  fi
fi

if [[ -n "$base" ]]; then
  changed="$(git diff --name-only --diff-filter=AM "$base" "$head")"
else
  changed="$(git diff --name-only --diff-filter=AM HEAD)"
fi

failed=0

while IFS= read -r file; do
  [[ -n "$file" ]] || continue
  [[ -f "$file" ]] || continue

  case "$file" in
    */generated/*|src/generated/*) continue ;;
  esac

  case "$file" in
    *.rs|*.py|*.js|*.jsx|*.ts|*.tsx|*.c|*.cc|*.cpp|*.h|*.hpp|*.sh)
      lines="$(wc -l < "$file")"
      if (( lines > 500 )); then
        echo "::error file=$file::Source file exceeds 500-line hard cap ($lines lines)"
        failed=1
      fi
      ;;
  esac
done <<< "$changed"

if [[ -n "$base" ]]; then
  added="$(git diff --name-only --diff-filter=A "$base" "$head")"
else
  added="$(git diff --name-only --diff-filter=A HEAD)"
fi

while IFS= read -r file; do
  [[ -n "$file" ]] || continue
  case "${file,,}" in
    */dockerfile|dockerfile|*docker-compose*|*docker_compose*)
      echo "::error file=$file::Docker build file or docker-compose file is prohibited"
      failed=1
      ;;
  esac
done <<< "$added"

while IFS= read -r file; do
  [[ -n "$file" ]] || continue
  [[ -f "$file" ]] || continue
  [[ "$file" == ".github/scripts/enforce-guidelines.sh" ]] && continue

  case "$file" in
    scripts/*|docs/*|README*|CONTRIBUTING*|AGENTS.md|.github/*)
      if git diff --unified=0 "$base" "$head" -- "$file" |
        grep -Eiq '^\+[^+].*[Dd][Oo][Cc][Kk][Ee][Rr]'; then
        echo "::error file=$file::Docker references are prohibited in scripts, CI, or docs"
        failed=1
      fi
      ;;
  esac
done <<< "$changed"

exit "$failed"
