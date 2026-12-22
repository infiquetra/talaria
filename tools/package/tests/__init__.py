"""Discovery loads the packager cases in table order."""

from __future__ import annotations

import importlib
import unittest
from fnmatch import fnmatch


_ORDER = (
    ("test_targets.py", "TargetTests", "test_target_table_is_exactly_the_four_targets"),
    ("test_versions.py", "VersionTests", "test_tag_version_rules"),
    ("test_binary.py", "BinaryTests", "test_header_reader_identifies_arch_and_static"),
    ("test_binary.py", "BinaryTests", "test_can_run_on_host"),
    ("test_binary.py", "BinaryTests", "test_version_line_rules"),
    ("test_archive.py", "ArchiveTests", "test_archive_layout_modes_and_owners"),
    (
        "test_archive.py",
        "ArchiveTests",
        "test_archive_holds_only_what_the_self_updater_accepts",
    ),
    ("test_archive.py", "ArchiveTests", "test_archive_bytes_are_reproducible"),
    ("test_archive.py", "ArchiveTests", "test_archive_refuses_bad_inputs"),
    ("test_checksums.py", "ChecksumTests", "test_sums_format_and_order"),
    ("test_checksums.py", "ChecksumTests", "test_sums_refuse_wrong_archive_set"),
    ("test_checksums.py", "ChecksumTests", "test_plan_upload_never_replaces"),
    ("test_formula.py", "FormulaTests", "test_formula_matches_golden"),
    (
        "test_formula.py",
        "FormulaTests",
        "test_formula_installs_completions_and_the_manual_page",
    ),
    ("test_formula.py", "FormulaTests", "test_formula_refuses_bad_inputs"),
    ("test_formula.py", "FormulaTests", "test_formula_is_valid_ruby"),
    ("test_cli.py", "CliTests", "test_usage_errors_and_exit_codes"),
    ("test_cli.py", "CliTests", "test_build_failure_paths"),
    ("test_release_notes.py", "ReleaseNotesTests", "test_rewrites_relative_links_and_preserves_fragments"),
    ("test_release_notes.py", "ReleaseNotesTests", "test_rewrites_every_link_form"),
    ("test_release_notes.py", "ReleaseNotesTests", "test_rewrites_the_checked_in_release_notes"),
    ("test_release_notes.py", "ReleaseNotesTests", "test_preserves_external_links_anchors_and_code"),
    ("test_release_notes.py", "ReleaseNotesTests", "test_appends_tag_specific_verification_commands"),
    ("test_release_notes.py", "ReleaseNotesTests", "test_reports_missing_notes"),
    ("test_release_notes.py", "ReleaseNotesTests", "test_rejects_an_invalid_tag_with_exit_two"),
    ("test_release_notes.py", "ReleaseNotesTests", "test_rejects_links_that_escape_the_repository"),
    ("test_workflows.py", "WorkflowTests", "test_release_and_package_workflows_shape"),
    ("test_workflows.py", "WorkflowTests", "test_publishes_curated_notes_for_a_final_tag"),
    ("test_workflows.py", "WorkflowTests", "test_prerelease_uses_generated_notes_even_if_final_notes_exist"),
    ("test_workflows.py", "WorkflowTests", "test_warns_and_generates_notes_when_final_notes_are_missing"),
    ("test_workflows.py", "WorkflowTests", "test_warns_and_generates_notes_when_the_tag_has_an_older_packager"),
    ("test_workflows.py", "WorkflowTests", "test_rerun_only_uploads_missing_assets_to_the_existing_release"),
    ("test_workflows.py", "WorkflowTests", "test_failed_release_creation_stays_visible"),
    ("test_workflows.py", "WorkflowTests", "test_release_workflow_permissions_are_least_privilege"),
    (
        "test_workflows.py",
        "WorkflowTests",
        "test_quoted_permission_keys_cannot_hide_a_write_override",
    ),
    ("test_workflows.py", "WorkflowTests", "test_unsupported_workflow_yaml_fails_closed"),
    ("test_docs.py", "DocsTests", "test_install_page_contents"),
    ("test_live_build.py", "LiveBuildTests", "test_host_target_builds_packs_and_checks"),
)


def load_tests(loader, standard_tests, pattern):
    selected = pattern or "test*.py"
    suite = unittest.TestSuite()
    for filename, class_name, method_name in _ORDER:
        if not fnmatch(filename, selected):
            continue
        module_name = filename[:-3]
        module = importlib.import_module(f"tests.{module_name}")
        case_cls = getattr(module, class_name)
        suite.addTest(case_cls(method_name))
    return suite
