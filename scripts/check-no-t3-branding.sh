#!/usr/bin/env bash
# Fail if a distributed surface uses the upstream editor's name or a logo filename.
# Historical license notes may name that project only under docs/pack.
#
# The scan is a matrix: every top-level path except docs/pack, plus every docs
# child except pack, against the content forms and logo filenames below.
# A new directory is covered without editing an allow-list.
set -euo pipefail

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="${JARVIS_BRANDING_ROOT:-$(cd "$script_dir/.." && pwd)}"
cd "$root"

# Pieces stay split so this file does not itself contain a forbidden form.
product='t3'
content_re="${product}[[:space:]_.\/-]*code|${product}'s|${product}[[:space:]]+logo|${product}[[:space:]]+name|${product}logo|pingdotgg/${product}"
file_re='(^|/)[^/]*('"${product}"'[-_]?code|'"${product}"'[-_]?logo|'"${product}"'logo|'"${product}"'code)[^/]*$|(^|/)'"${product}"'\.(png|svg|ico|webp|jpg|jpeg|gif)$'

hits=0
report=""
scanned=()

add_hit() {
  report+="$1"$'\n'
  hits=1
}

scan() {
  local path="$1"
  local content file
  [[ -e "$path" ]] || return 0
  scanned+=("$path")
  content="$(
    grep -RInHE -i --binary-files=without-match \
      --exclude-dir=node_modules \
      --exclude-dir=target \
      --exclude-dir=dist \
      --exclude-dir=.vite \
      --exclude-dir=playwright-report \
      --exclude-dir=test-results \
      --exclude-dir=.git \
      -e "$content_re" \
      "$path" || true
  )"
  if [[ -n "$content" ]]; then
    add_hit "$content"
  fi
  while IFS= read -r file; do
    [[ -z "$file" ]] && continue
    shopt -s nocasematch
    if [[ "$file" =~ $file_re ]]; then
      add_hit "logo filename: $file"
    fi
    shopt -u nocasematch
  done < <(
    find "$path" \
      \( -name node_modules -o -name target -o -name dist -o -name .vite -o -name .git \
        -o -name playwright-report -o -name test-results \) -prune \
      -o -print
  )
}

shopt -s nullglob
entries=()
while IFS= read -r entry; do
  entries+=("$entry")
done < <(find . -mindepth 1 -maxdepth 1 -printf '%P\n' | sort)

for entry in "${entries[@]}"; do
  case "$entry" in
    .git | target | node_modules) continue ;;
    docs)
      while IFS= read -r child; do
        [[ "$child" == "pack" ]] && continue
        scan "docs/$child"
      done < <(find docs -mindepth 1 -maxdepth 1 -printf '%P\n' | sort)
      ;;
    *) scan "$entry" ;;
  esac
done

if [[ "$hits" -ne 0 ]]; then
  echo "Upstream editor branding found in a distributed surface." >&2
  printf '%s' "$report" >&2
  exit 1
fi

# On the real tree, also prove each forbidden cell is rejected. Fixture runs
# set JARVIS_BRANDING_ROOT and skip this, so the proof cannot recurse.
if [[ -z "${JARVIS_BRANDING_ROOT:-}" && "${JARVIS_BRANDING_MATRIX_TEST:-}" != "1" ]]; then
  JARVIS_BRANDING_MATRIX_TEST=1 bash "$script_dir/test-branding-matrix.sh"
fi

echo "branding matrix: ${#scanned[@]} surfaces; spaced, punctuated, and joined name; possessive; logo phrase; name phrase; logo token; upstream path; logo filenames; docs/pack excluded"
echo "No upstream editor branding in distributed surfaces."
