#!/usr/bin/env bash
# Proves the branding matrix rejects each forbidden form, including surfaces and
# spellings the narrow grep missed, and still allows docs/pack plus an innocent
# "3 code" phrase. This does not mark a story passed.
set -euo pipefail

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
checker="$script_dir/check-no-t3-branding.sh"
roots=()

cleanup() {
  local dir
  for dir in "${roots[@]}"; do
    rm -rf "$dir"
  done
}
trap cleanup EXIT

# Build a forbidden string without writing that string into this file.
form() {
  printf '%s' "$@"
}

new_root() {
  local dir
  dir="$(mktemp -d)"
  roots+=("$dir")
  mkdir -p "$dir/apps" "$dir/docs/pack"
  printf 'Jarvis\n' >"$dir/apps/README.md"
  printf '%s\n' "$dir"
}

run_checker() {
  local dir="$1"
  set +e
  JARVIS_BRANDING_ROOT="$dir" JARVIS_BRANDING_MATRIX_TEST=1 \
    bash "$checker" >"$dir/out.txt" 2>"$dir/err.txt"
  local code=$?
  set -e
  printf '%s\n' "$code"
}

expect_reject() {
  local label="$1"
  local rel="$2"
  local body="$3"
  local dir
  dir="$(new_root)"
  mkdir -p "$dir/$(dirname "$rel")"
  printf '%s\n' "$body" >"$dir/$rel"
  local code
  code="$(run_checker "$dir")"
  if [[ "$code" -eq 0 ]]; then
    echo "matrix gap: $label was accepted" >&2
    exit 1
  fi
  if ! grep -q 'Upstream editor branding found' "$dir/err.txt"; then
    echo "matrix gap: $label failed for another reason" >&2
    cat "$dir/err.txt" >&2
    exit 1
  fi
  if ! grep -q -F "$rel" "$dir/err.txt"; then
    echo "matrix gap: $label did not name $rel" >&2
    cat "$dir/err.txt" >&2
    exit 1
  fi
  echo "criterion: $label is rejected"
}

expect_allow() {
  local label="$1"
  local dir="$2"
  local code
  code="$(run_checker "$dir")"
  if [[ "$code" -ne 0 ]]; then
    echo "matrix gap: $label was rejected" >&2
    cat "$dir/err.txt" >&2
    exit 1
  fi
  if ! grep -q 'No upstream editor branding in distributed surfaces.' "$dir/out.txt"; then
    echo "matrix gap: $label did not finish clean" >&2
    cat "$dir/out.txt" >&2
    exit 1
  fi
  echo "criterion: $label is allowed"
}

spaced="$(form 'T' '3' ' Code')"
lower_spaced="$(form 't' '3' ' code')"
hyphen="$(form 't' '3' '-code')"
under="$(form 'T' '3' '_Code')"
dotted="$(form 'T' '3' '.Code')"
slashed="$(form 't' '3' '/code')"
joined="$(form 'T' '3' 'Code')"
lower_joined="$(form 't' '3' 'code')"
possessive="$(form 'T' '3' "'s")"
logo_phrase="$(form 'T' '3' ' logo')"
lower_logo="$(form 't' '3' ' logo')"
name_phrase="$(form 'T' '3' ' name')"
logo_token="$(form 't' '3' 'logo')"
upstream_joined="$(form 'pingdotgg/' 't' '3' 'code')"
upstream_hyphen="$(form 'pingdotgg/' 't' '3' '-code')"

expect_reject "spaced name on the old app surface" "apps/web/index.html" "$spaced"
expect_reject "lowercase spaced name the case-sensitive grep missed" "apps/web/index.html" "$lower_spaced"
expect_reject "hyphenated name in sidecars" "sidecars/note.txt" "$hyphen"
expect_reject "underscored name in schema" "schema/note.json" "$under"
expect_reject "dotted name in the cursor rules" ".cursor/rules/note.md" "$dotted"
expect_reject "slashed name in factory state" "factory/note.json" "$slashed"
expect_reject "joined name in schema" "schema/events.json" "$joined"
expect_reject "lowercase joined name in examples" "examples/note.txt" "$lower_joined"
expect_reject "possessive in docs/adr" "docs/adr/note.md" "$possessive"
expect_reject "logo phrase in docs/evidence" "docs/evidence/note.md" "$logo_phrase"
expect_reject "lowercase logo phrase in seed notes" "seed/note.md" "$lower_logo"
expect_reject "name phrase in KNOWN_ISSUES.md" "KNOWN_ISSUES.md" "$name_phrase"
expect_reject "logo token in Cargo.toml" "Cargo.toml" "$logo_token"
expect_reject "upstream joined path in .github" ".github/workflows/note.yml" "$upstream_joined"
expect_reject "upstream hyphenated path in scripts" "scripts/note.sh" "$upstream_hyphen"

logo_svg="$(form 't' '3' '-logo.svg')"
logo_png="$(form 'T' '3' '.png')"
expect_reject "hyphenated logo filename in sidecars" "sidecars/$logo_svg" "Jarvis"
expect_reject "logo image filename in apps" "apps/$logo_png" "Jarvis"

pack="$(new_root)"
mkdir -p "$pack/docs/pack"
cat >"$pack/docs/pack/audit.md" <<EOF
$spaced
$lower_spaced
$hyphen
$under
$dotted
$slashed
$joined
$lower_joined
$possessive
$logo_phrase
$lower_logo
$name_phrase
$logo_token
$upstream_joined
$upstream_hyphen
EOF
expect_allow "historical name under docs/pack" "$pack"

innocent="$(new_root)"
printf 'step 3 code review\n' >"$innocent/apps/README.md"
checker_name="$(form 'check-no-' 't' '3' '-branding.sh')"
mkdir -p "$innocent/scripts"
printf 'echo Jarvis\n' >"$innocent/scripts/$checker_name"
expect_allow "innocent phrase step 3 code and the checker filename" "$innocent"

echo "branding matrix fixtures: rejected the widened cells; allowed docs/pack; allowed the innocent phrase"
