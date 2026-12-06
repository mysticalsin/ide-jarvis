//! Release checksum integrity script.
//!
//! Runs `scripts/check-release-checksums.test.sh`. Each criterion is named in
//! that script. Exit 0 means those checks held. It does not mark a story passed.

use std::process::Command;

const CRITERIA: &[&str] = &[
    "matching_files_exit_0",
    "hash_matches_sha256sum_for_abc",
    "hash_matches_sha256sum_for_empty_file",
    "hash_matches_sha256sum_for_large_file",
    "changed_byte_is_checksum_mismatch",
    "missing_listed_file",
    "unlisted_extra_file",
    "malformed_line",
    "uppercase_hash_rejected",
    "missing_manifest",
    "empty_manifest",
    "missing_trailing_newline",
    "single_space_separator_rejected",
    "binary_mode_marker_accepted",
    "path_traversal_rejected",
    "absolute_path_rejected",
    "symlink_rejected_and_outside_bytes_not_hashed",
    "symlink_directory_is_not_walked",
    "write_refuses_symlink_and_keeps_existing_manifest",
    "write_then_check_is_byte_identical",
    "manifest_lists_paths_in_sorted_order",
    "nested_directory_and_space_in_name",
    "subdirectory_sha256sums_is_an_artifact",
    "check_does_not_modify_the_release",
    "usage_errors_exit_2",
    "write_on_empty_directory_creates_no_manifest",
    "newline_in_filename_is_rejected",
    "duplicate_path_rejected",
    "fifo_is_not_hashed",
    "mismatch_does_not_print_checksums_match",
    "output_does_not_claim_a_story_pass",
    "shell_wrapper_matches_python",
];

#[test]
fn release_checksum_script_holds_each_named_acceptance_criterion() {
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../scripts/check-release-checksums.test.sh");
    let output = Command::new("bash")
        .arg(&script)
        .output()
        .expect("run release checksum acceptance script");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "checksum acceptance script failed\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(
        stderr.is_empty(),
        "checksum acceptance script wrote to stderr:\n{stderr}"
    );
    for name in CRITERIA {
        let line = format!("CRITERION {name}: held");
        assert!(
            stdout.lines().any(|item| item == line),
            "missing {line}\nstdout:\n{stdout}"
        );
    }
    assert!(
        !stdout.contains("VERDICT") && !stderr.contains("VERDICT"),
        "acceptance output must not invent a verdict\n{stdout}"
    );
    assert!(
        stdout
            .lines()
            .any(|item| item == "checksum script tests: 32 held"),
        "missing tally\n{stdout}"
    );
}
