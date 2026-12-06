#!/usr/bin/env bash
# Acceptance checks for scripts/check-release-checksums.sh.
# Each hold names one criterion. "held" means that check behaved as asserted.
# It does not mark a story passed.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
check=$here/check-release-checksums.sh
py=$here/check-release-checksums.py
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
failed=0
status=0
out=$work/last.out
err=$work/last.err

if ! command -v python3 >/dev/null 2>&1; then
  printf 'python3 is not on PATH\n' >&2
  exit 1
fi
if ! command -v timeout >/dev/null 2>&1; then
  printf 'timeout is not on PATH\n' >&2
  exit 1
fi

file_hash() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | awk '{print $1}'
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$1" | awk '{print $1}'
  else
    python3 -c 'import hashlib,sys; print(hashlib.sha256(open(sys.argv[1],"rb").read()).hexdigest())' "$1"
  fi
}

newdir() {
  mktemp -d "$work/case.XXXXXX"
}

run_check() {
  out=$work/last.out
  err=$work/last.err
  : >"$out"
  : >"$err"
  set +e
  timeout 10 "$check" "$@" >"$out" 2>"$err"
  status=$?
  set -e
  if [[ "$status" -eq 124 ]]; then
    printf 'timed out\n' >>"$err"
  fi
  return 0
}

hold() {
  local name=$1
  if "$name"; then
    printf 'CRITERION %s: held\n' "$name"
  else
    printf 'CRITERION %s: failed\n' "$name" >&2
    printf 'status=%s\n' "$status" >&2
    printf 'stdout:\n' >&2
    cat "$out" >&2 || true
    printf 'stderr:\n' >&2
    cat "$err" >&2 || true
    failed=1
  fi
}

matching_files_exit_0() {
  local dir
  dir=$(newdir)
  printf 'one' >"$dir/one.txt"
  run_check --write "$dir"
  [[ "$status" -eq 0 ]] || return 1
  run_check "$dir"
  [[ "$status" -eq 0 ]] || return 1
  grep -qx 'ok one.txt' "$out" || return 1
  grep -qx 'checksums match: 1 files' "$out" || return 1
  [[ ! -s "$err" ]] || return 1
}

hash_matches_sha256sum_for_abc() {
  local dir expected
  dir=$(newdir)
  printf 'abc' >"$dir/abc.txt"
  expected=$(file_hash "$dir/abc.txt")
  run_check --write "$dir"
  [[ "$status" -eq 0 ]] || return 1
  grep -qx "${expected}  abc.txt" "$dir/SHA256SUMS" || return 1
}

hash_matches_sha256sum_for_empty_file() {
  local dir expected
  dir=$(newdir)
  : >"$dir/empty.bin"
  expected=$(file_hash "$dir/empty.bin")
  run_check --write "$dir"
  [[ "$status" -eq 0 ]] || return 1
  grep -qx "${expected}  empty.bin" "$dir/SHA256SUMS" || return 1
}

hash_matches_sha256sum_for_large_file() {
  local dir expected
  dir=$(newdir)
  python3 -c 'import sys; open(sys.argv[1],"wb").write(b"x"*(1024*1024+3))' "$dir/big.bin"
  expected=$(file_hash "$dir/big.bin")
  run_check --write "$dir"
  [[ "$status" -eq 0 ]] || return 1
  grep -qx "${expected}  big.bin" "$dir/SHA256SUMS" || return 1
}

changed_byte_is_checksum_mismatch() {
  local dir
  dir=$(newdir)
  printf 'abc' >"$dir/abc.txt"
  run_check --write "$dir"
  [[ "$status" -eq 0 ]] || return 1
  printf 'abd' >"$dir/abc.txt"
  run_check "$dir"
  [[ "$status" -eq 1 ]] || return 1
  grep -q 'FAIL abc.txt: checksum mismatch: expected ' "$err" || return 1
  grep -q ' actual ' "$err" || return 1
}

missing_listed_file() {
  local dir
  dir=$(newdir)
  printf 'abc' >"$dir/abc.txt"
  run_check --write "$dir"
  [[ "$status" -eq 0 ]] || return 1
  rm "$dir/abc.txt"
  run_check "$dir"
  [[ "$status" -eq 1 ]] || return 1
  grep -qx 'FAIL abc.txt: missing' "$err" || return 1
}

unlisted_extra_file() {
  local dir
  dir=$(newdir)
  printf 'abc' >"$dir/abc.txt"
  run_check --write "$dir"
  [[ "$status" -eq 0 ]] || return 1
  printf 'z' >"$dir/extra.txt"
  run_check "$dir"
  [[ "$status" -eq 1 ]] || return 1
  grep -qx 'FAIL extra.txt: not listed' "$err" || return 1
}

malformed_line() {
  local dir
  dir=$(newdir)
  printf 'abc' >"$dir/abc.txt"
  printf 'not-a-hash  abc.txt\n' >"$dir/SHA256SUMS"
  run_check "$dir"
  [[ "$status" -eq 1 ]] || return 1
  grep -q 'FAIL SHA256SUMS:1: malformed line' "$err" || return 1
}

uppercase_hash_rejected() {
  local dir expected
  dir=$(newdir)
  printf 'abc' >"$dir/abc.txt"
  expected=$(file_hash "$dir/abc.txt")
  printf '%s  abc.txt\n' "${expected^^}" >"$dir/SHA256SUMS"
  run_check "$dir"
  [[ "$status" -eq 1 ]] || return 1
  grep -q 'malformed line' "$err" || return 1
}

missing_manifest() {
  local dir
  dir=$(newdir)
  printf 'abc' >"$dir/abc.txt"
  run_check "$dir"
  [[ "$status" -eq 1 ]] || return 1
  grep -qx 'FAIL SHA256SUMS: missing' "$err" || return 1
}

empty_manifest() {
  local dir
  dir=$(newdir)
  printf 'abc' >"$dir/abc.txt"
  : >"$dir/SHA256SUMS"
  run_check "$dir"
  [[ "$status" -eq 1 ]] || return 1
  grep -qx 'FAIL SHA256SUMS: empty' "$err" || return 1
}

missing_trailing_newline() {
  local dir expected
  dir=$(newdir)
  printf 'abc' >"$dir/abc.txt"
  expected=$(file_hash "$dir/abc.txt")
  printf '%s  abc.txt' "$expected" >"$dir/SHA256SUMS"
  run_check "$dir"
  [[ "$status" -eq 1 ]] || return 1
  grep -q 'malformed line' "$err" || return 1
}

single_space_separator_rejected() {
  local dir expected
  dir=$(newdir)
  printf 'abc' >"$dir/abc.txt"
  expected=$(file_hash "$dir/abc.txt")
  printf '%s abc.txt\n' "$expected" >"$dir/SHA256SUMS"
  run_check "$dir"
  [[ "$status" -eq 1 ]] || return 1
  grep -q 'malformed line' "$err" || return 1
}

binary_mode_marker_accepted() {
  local dir expected
  dir=$(newdir)
  printf 'abc' >"$dir/abc.txt"
  expected=$(file_hash "$dir/abc.txt")
  printf '%s *abc.txt\n' "$expected" >"$dir/SHA256SUMS"
  run_check "$dir"
  [[ "$status" -eq 0 ]] || return 1
  grep -qx 'ok abc.txt' "$out" || return 1
}

path_traversal_rejected() {
  local dir secret_hash
  dir=$(newdir)
  printf 'secret-bytes' >"$work/secret"
  secret_hash=$(file_hash "$work/secret")
  printf '%s  ../secret\n' "$secret_hash" >"$dir/SHA256SUMS"
  run_check "$dir"
  [[ "$status" -eq 1 ]] || return 1
  grep -q 'path not allowed: ../secret' "$err" || return 1
  ! grep -q 'checksums match:' "$out" || return 1
  ! grep -F "$secret_hash" "$out" >/dev/null || return 1
  ! grep -F "$secret_hash" "$err" >/dev/null || return 1
}

absolute_path_rejected() {
  local dir secret secret_hash
  dir=$(newdir)
  secret=$work/absolute-secret
  printf 'absolute-secret' >"$secret"
  secret_hash=$(file_hash "$secret")
  printf '%s  %s\n' "$secret_hash" "$secret" >"$dir/SHA256SUMS"
  run_check "$dir"
  [[ "$status" -eq 1 ]] || return 1
  grep -q 'path not allowed:' "$err" || return 1
  ! grep -F "$secret_hash" "$out" >/dev/null || return 1
  ! grep -F "$secret_hash" "$err" >/dev/null || return 1
}

symlink_rejected_and_outside_bytes_not_hashed() {
  local dir outside outside_hash
  dir=$(newdir)
  outside=$work/outside
  printf 'outside-unique' >"$outside"
  outside_hash=$(file_hash "$outside")
  ln -s "$outside" "$dir/jump"
  printf '%s  jump\n' "$outside_hash" >"$dir/SHA256SUMS"
  run_check "$dir"
  [[ "$status" -eq 1 ]] || return 1
  grep -qx 'FAIL jump: symlink not allowed' "$err" || return 1
  ! grep -q '^ok ' "$out" || return 1
  ! grep -q 'checksums match:' "$out" || return 1
  ! grep -F "$outside_hash" "$err" >/dev/null || return 1
}

symlink_directory_is_not_walked() {
  local dir outside outside_hash
  dir=$(newdir)
  outside=$work/secret-dir
  mkdir -p "$outside"
  printf 'hidden' >"$outside/hidden.txt"
  outside_hash=$(file_hash "$outside/hidden.txt")
  ln -s "$outside" "$dir/outlink"
  printf 'keep' >"$dir/keep.txt"
  run_check --write "$dir"
  [[ "$status" -eq 1 ]] || return 1
  [[ ! -e "$dir/SHA256SUMS" ]] || return 1
  grep -qx 'FAIL outlink: symlink not allowed' "$err" || return 1
  ! grep -F "$outside_hash" "$out" >/dev/null || return 1
  ! grep -F "$outside_hash" "$err" >/dev/null || return 1
}

write_refuses_symlink_and_keeps_existing_manifest() {
  local dir
  dir=$(newdir)
  printf 'keep' >"$dir/keep.txt"
  run_check --write "$dir"
  [[ "$status" -eq 0 ]] || return 1
  cp "$dir/SHA256SUMS" "$dir/saved"
  ln -s "$work" "$dir/jump"
  run_check --write "$dir"
  [[ "$status" -eq 1 ]] || return 1
  cmp "$dir/saved" "$dir/SHA256SUMS" || return 1
  grep -qx 'FAIL jump: symlink not allowed' "$err" || return 1
}

write_then_check_is_byte_identical() {
  local dir
  dir=$(newdir)
  printf 'a' >"$dir/a.txt"
  printf 'b' >"$dir/b.txt"
  run_check --write "$dir"
  [[ "$status" -eq 0 ]] || return 1
  cp "$dir/SHA256SUMS" "$work/saved-manifest"
  run_check "$dir"
  [[ "$status" -eq 0 ]] || return 1
  run_check --write "$dir"
  [[ "$status" -eq 0 ]] || return 1
  cmp "$work/saved-manifest" "$dir/SHA256SUMS" || return 1
}

manifest_lists_paths_in_sorted_order() {
  local dir
  dir=$(newdir)
  printf 'b' >"$dir/b.txt"
  printf 'a' >"$dir/a.txt"
  run_check --write "$dir"
  [[ "$status" -eq 0 ]] || return 1
  [[ "$(awk 'NR==1 { print $2 }' "$dir/SHA256SUMS")" == "a.txt" ]] || return 1
  [[ "$(awk 'NR==2 { print $2 }' "$dir/SHA256SUMS")" == "b.txt" ]] || return 1
}

nested_directory_and_space_in_name() {
  local dir
  dir=$(newdir)
  mkdir -p "$dir/sub dir"
  printf 'z' >"$dir/sub dir/my file.txt"
  run_check --write "$dir"
  [[ "$status" -eq 0 ]] || return 1
  grep -qx ".*  sub dir/my file.txt" "$dir/SHA256SUMS" || return 1
  run_check "$dir"
  [[ "$status" -eq 0 ]] || return 1
  grep -qx 'ok sub dir/my file.txt' "$out" || return 1
}

subdirectory_sha256sums_is_an_artifact() {
  local dir lines
  dir=$(newdir)
  mkdir -p "$dir/nested"
  printf 'n' >"$dir/nested/SHA256SUMS"
  printf 't' >"$dir/top.txt"
  run_check --write "$dir"
  [[ "$status" -eq 0 ]] || return 1
  lines=$(grep -c '  ' "$dir/SHA256SUMS")
  [[ "$lines" -eq 2 ]] || return 1
  grep -q '  nested/SHA256SUMS$' "$dir/SHA256SUMS" || return 1
  ! awk '{ print $2 }' "$dir/SHA256SUMS" | grep -qx 'SHA256SUMS' || return 1
}

check_does_not_modify_the_release() {
  local dir before after
  dir=$(newdir)
  printf 'abc' >"$dir/abc.txt"
  run_check --write "$dir"
  [[ "$status" -eq 0 ]] || return 1
  before=$(file_hash "$dir/SHA256SUMS")
  run_check "$dir"
  [[ "$status" -eq 0 ]] || return 1
  after=$(file_hash "$dir/SHA256SUMS")
  [[ "$before" == "$after" ]] || return 1
  [[ "$(file_hash "$dir/abc.txt")" == "$(printf 'abc' | if command -v sha256sum >/dev/null; then sha256sum | awk '{print $1}'; else shasum -a 256 | awk '{print $1}'; fi)" ]] || return 1
}

usage_errors_exit_2() {
  run_check
  [[ "$status" -eq 2 ]] || return 1
  run_check --write
  [[ "$status" -eq 2 ]] || return 1
  run_check "$work/no-such-release-dir"
  [[ "$status" -eq 2 ]] || return 1
  printf 'file' >"$work/not-a-dir"
  run_check "$work/not-a-dir"
  [[ "$status" -eq 2 ]] || return 1
}

write_on_empty_directory_creates_no_manifest() {
  local dir
  dir=$(newdir)
  run_check --write "$dir"
  [[ "$status" -eq 1 ]] || return 1
  [[ ! -e "$dir/SHA256SUMS" ]] || return 1
  grep -qx 'FAIL release: no artifacts' "$err" || return 1
}

newline_in_filename_is_rejected() {
  local dir
  dir=$(newdir)
  python3 - "$dir" <<'PY'
import pathlib, sys
pathlib.Path(sys.argv[1], "a\nb").write_text("x")
PY
  run_check --write "$dir"
  [[ "$status" -eq 1 ]] || return 1
  [[ ! -e "$dir/SHA256SUMS" ]] || return 1
  grep -q 'path not allowed' "$err" || return 1
}

duplicate_path_rejected() {
  local dir expected
  dir=$(newdir)
  printf 'abc' >"$dir/abc.txt"
  expected=$(file_hash "$dir/abc.txt")
  printf '%s  abc.txt\n%s  abc.txt\n' "$expected" "$expected" >"$dir/SHA256SUMS"
  run_check "$dir"
  [[ "$status" -eq 1 ]] || return 1
  grep -q 'duplicate path: abc.txt' "$err" || return 1
}

fifo_is_not_hashed() {
  local dir
  dir=$(newdir)
  printf 'keep' >"$dir/keep.txt"
  mkfifo "$dir/pipe"
  run_check --write "$dir"
  [[ "$status" -eq 1 ]] || return 1
  [[ ! -e "$dir/SHA256SUMS" ]] || return 1
  grep -q 'FAIL pipe: not a regular file' "$err" || return 1
}

mismatch_does_not_print_checksums_match() {
  local dir
  dir=$(newdir)
  printf 'abc' >"$dir/abc.txt"
  printf 'other' >"$dir/other.txt"
  run_check --write "$dir"
  [[ "$status" -eq 0 ]] || return 1
  printf 'zzz' >"$dir/abc.txt"
  run_check "$dir"
  [[ "$status" -eq 1 ]] || return 1
  grep -q 'checksum mismatch' "$err" || return 1
  ! grep -q 'checksums match:' "$out" || return 1
  ! grep -q 'checksums match:' "$err" || return 1
  ! grep -q '^ok ' "$out" || return 1
}

output_does_not_claim_a_story_pass() {
  local dir
  dir=$(newdir)
  printf 'abc' >"$dir/abc.txt"
  run_check --write "$dir"
  [[ "$status" -eq 0 ]] || return 1
  ! grep -q 'VERDICT' "$out" || return 1
  ! grep -q 'passes: true' "$out" || return 1
  run_check "$dir"
  [[ "$status" -eq 0 ]] || return 1
  ! grep -q 'VERDICT' "$out" || return 1
  ! grep -q 'passes: true' "$out" || return 1
  printf 'nope' >"$dir/abc.txt"
  run_check "$dir"
  [[ "$status" -eq 1 ]] || return 1
  ! grep -q 'VERDICT' "$err" || return 1
  ! grep -q 'passes: true' "$err" || return 1
}

shell_wrapper_matches_python() {
  local dir
  dir=$(newdir)
  printf 'abc' >"$dir/abc.txt"
  run_check --write "$dir"
  [[ "$status" -eq 0 ]] || return 1
  run_check "$dir"
  [[ "$status" -eq 0 ]] || return 1
  cp "$out" "$work/shell.out"
  python3 "$py" "$dir" >"$work/py.out"
  cmp "$work/shell.out" "$work/py.out" || return 1
}

hold matching_files_exit_0
hold hash_matches_sha256sum_for_abc
hold hash_matches_sha256sum_for_empty_file
hold hash_matches_sha256sum_for_large_file
hold changed_byte_is_checksum_mismatch
hold missing_listed_file
hold unlisted_extra_file
hold malformed_line
hold uppercase_hash_rejected
hold missing_manifest
hold empty_manifest
hold missing_trailing_newline
hold single_space_separator_rejected
hold binary_mode_marker_accepted
hold path_traversal_rejected
hold absolute_path_rejected
hold symlink_rejected_and_outside_bytes_not_hashed
hold symlink_directory_is_not_walked
hold write_refuses_symlink_and_keeps_existing_manifest
hold write_then_check_is_byte_identical
hold manifest_lists_paths_in_sorted_order
hold nested_directory_and_space_in_name
hold subdirectory_sha256sums_is_an_artifact
hold check_does_not_modify_the_release
hold usage_errors_exit_2
hold write_on_empty_directory_creates_no_manifest
hold newline_in_filename_is_rejected
hold duplicate_path_rejected
hold fifo_is_not_hashed
hold mismatch_does_not_print_checksums_match
hold output_does_not_claim_a_story_pass
hold shell_wrapper_matches_python

if [[ "$failed" -ne 0 ]]; then
  printf 'checksum script tests: failed\n' >&2
  exit 1
fi
printf 'checksum script tests: 32 held\n'
exit 0
