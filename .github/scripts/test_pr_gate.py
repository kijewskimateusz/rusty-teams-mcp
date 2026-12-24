"""Synthetic pull requests. No GitHub writes or live inputs."""

from contextlib import redirect_stderr, redirect_stdout
import io
import json
import os
from pathlib import Path
import unittest
from unittest.mock import patch

from pr_gate import check, main


BODY = """## Summary
Show when the menu is ready.

## AI model
None

## Tests
Ran the portable suite. Native checks were not run.

## Review
- Standards review by A — no findings
- Behavior review by B — one finding
  - Fixed the count for the last item.
"""


class DescriptionTests(unittest.TestCase):
    def test_description_is_enough_without_title_issue_or_native_build(self):
        self.assertEqual(check(BODY, []), [])

    def test_examples_cannot_fill_in_hidden_or_missing_sections(self):
        for fence in ("```", "~~~"):
            body = "## Summary\n<!-- hidden -->\n\n" + fence + "markdown\n" + BODY + fence
            missing = check(body, [])
            self.assertEqual(len(missing), 4)
            for name in ("Summary", "AI model", "Tests", "Review"):
                self.assertIn(f"**{name}**", " ".join(missing))

    def test_findings_examples_and_repeated_entries_do_not_count_as_reviews(self):
        first = BODY.split("- Behavior")[0]
        for extra in ("  - Fixed a finding", "Continuation", "<!-- - Review B -->",
                      "- Standards review by A — no findings", "```\n- Review B\n```"):
            with self.subTest(extra=extra):
                errors = check(first + extra, [])
                self.assertEqual(len(errors), 1)
                self.assertIn("**Review**", errors[0])
        self.assertEqual(check(first + "2. Behavior review by B", []), [])

    def test_examples_cannot_open_comments_or_close_on_indented_code(self):
        self.assertEqual(check("```html\n<!--\n```\n" + BODY, []), [])
        example = "```markdown\n    ```\n- Reviewer B\n```\n"
        self.assertTrue(check(BODY.split("- Behavior")[0] + example, []))
        self.assertTrue(check("<!--\n" + BODY + "-->\n", []))
        self.assertTrue(check("<!--\n" + BODY, []))

    def test_list_fences_hide_examples_without_hiding_later_sections(self):
        for marker in ("- ", "1. ", "10. "):
            indent = " " * len(marker)
            sample = f"{marker}```markdown\n{indent}![demo](demo.png)\n{indent}```\n"
            self.assertTrue(check(BODY + "## Screenshot\n" + sample, ["macos/Menu.swift"]))
            self.assertEqual(check(sample + BODY, []), [])

    def test_parentheses_in_image_names_do_not_replace_the_closing_delimiter(self):
        body = BODY + "## Screenshot\n"
        for image in ("![demo](menu(1).png", "![demo](menu(1.png)", r"![demo](menu\)"):
            self.assertTrue(check(body + image, ["macos/Menu.swift"]))
        for image in (r"![demo](menu\(1\).png)", "![demo](menu(1).png)"):
            self.assertEqual(check(body + image, ["macos/Menu.swift"]), [])

    def test_only_production_swift_needs_evidence_in_screenshot(self):
        self.assertEqual(check(BODY, ["macos/Tests/Panel.swift", "macos/Info.plist"]), [])
        paths = ["macos/Panel.swift"]
        example = "![Demo](demo.png)"
        body = BODY + example + "\n## Screenshot\n"
        for evidence in ("", "demo.png", "![]()", "<img>", "<!-- " + example + " -->",
                         "- [ ] No visible change: backend only", "- [x] No visible change — ",
                         "`![demo](example.png)`"):
            with self.subTest(evidence=evidence):
                self.assertIn("**Screenshot**", " ".join(check(body + evidence, paths)))
        for evidence in (example, '<img width="200" src="https://example.org/demo.png">',
                         '<img width="200"\n src="https://example.org/demo.png">',
                         '<img width="200"\n    src="https://example.org/demo.png">',
                         '![demo](menu(1).png)',
                         '![demo](menu(round(1)).png)', '![demo](\n    demo.png\n)',
                         "- [x] No visible change — only the storage format changed."):
            with self.subTest(evidence=evidence):
                self.assertEqual(check(body + evidence, paths), [])

    def test_image_placeholder_and_indented_code_are_not_screenshots(self):
        for text in ('<img data-src="preview.png">', "    ![example](code.png)", "![example](<>)",
                     "# Additional notes\n![demo](other.png)"):
            with self.subTest(text=text):
                self.assertTrue(check(BODY + "## Screenshot\n" + text, ["macos/Menu.swift"]))

    def test_scope_and_vendor_explanation_are_checked_together(self):
        for folder in ("openspec", ".specify", ".kiro"):
            errors = check(BODY + "vendor is mentioned here", [folder + "/plan", "vendor/lib"])
            self.assertEqual(len(errors), 2)
            self.assertIn(folder, " ".join(errors))
            self.assertIn("vendor", " ".join(errors))
        self.assertEqual(check(BODY.replace("Show", "Update vendor to show"), ["vendor/lib"]), [])
        for summary in ("vendor/", "Display VendorId.", "`vendor/lib`"):
            body = BODY.replace("Show when the menu is ready.", summary)
            self.assertIn("vendor", " ".join(check(body, ["vendor/lib"])))


def pull(body=BODY, count=1, head="head"):
    return {"body": body, "changed_files": count, "head": {"sha": head}, "base": {"sha": "base"}}


class ReadOnlyTests(unittest.TestCase):
    def validate(self, responses, local=False):
        def read(request, timeout):
            self.assertEqual(request.get_method(), "GET")
            self.assertTrue(request.full_url.startswith("https://api.github.com/repos/example/project/pulls/42"))
            response = next(pages)
            if isinstance(response, Exception):
                raise response
            return io.BytesIO(json.dumps(response).encode())

        pages = iter(responses)
        env = {"GITHUB_REPOSITORY": "example/project", "PR_NUMBER": "42", "PR_HEAD_SHA": "head",
               "GITHUB_ACTIONS": "true"}
        output = io.StringIO()
        annotations = io.StringIO()
        with patch.dict(os.environ, env, clear=True), redirect_stdout(output), redirect_stderr(annotations):
            with patch("urllib.request.urlopen", side_effect=read) as github:
                status = main(["--dry-run", "https://github.com/example/project/pull/42"] if local else [])
        self.urls = [call.args[0].full_url for call in github.call_args_list]
        self.annotations = annotations.getvalue()
        return status, output.getvalue()

    def test_only_actions_annotates_missing_items_and_technical_failures(self):
        data = [pull(), [{"filename": "a"}], pull("::error::private")]
        self.validate(data)
        self.assertEqual(self.annotations.count("::error"), 4)
        self.assertIn("Review", self.annotations)
        self.assertNotIn("private", self.annotations)
        self.validate(data, local=True)
        self.assertEqual(self.annotations, "")
        self.validate([OSError("private")])
        self.assertIn("::error", self.annotations)
        self.assertIn("API access", self.annotations)
        self.assertNotIn("private", self.annotations)

    def test_local_and_ci_use_the_latest_description_with_no_exemptions(self):
        template = (Path(__file__).parents[1] / "pull_request_template.md").read_text()
        for author in ("OWNER", "MEMBER", "COLLABORATOR", "NONE", "BOT"):
            pr = dict(pull(template), draft=True, author_association=author,
                      labels=[{"name": "gate: skip"}, {"name": "gate: no visual"}])
            data = [pull(), [{"filename": "macos/Menu.swift"}], pr]
            status, report = self.validate(data)
            self.assertEqual(status, 1)
            for name in ("Summary", "AI model", "Tests", "Review", "Screenshot"):
                self.assertIn(f"**{name}**", report)
            self.assertEqual(self.validate(data, local=True), (status, report))
        data = [pull(None), [{"filename": "a"}], dict(pull(), title="feat: unrelated")]
        for local in (True, False):
            status, report = self.validate(data, local)
            self.assertEqual(status, 0)
            self.assertIn("ready for review", report)

    def test_both_names_on_the_last_page_count(self):
        pr = pull(count=101)
        page = [{"filename": str(i)} for i in range(100)]
        rename = {"filename": "vendor/Menu.swift", "previous_filename": "macos/Menu.swift", "status": "renamed"}
        status, report = self.validate([pr, page, [rename], pr])
        self.assertEqual(status, 1)
        self.assertIn("vendor", report)
        self.assertIn("Screenshot", report)
        self.assertTrue(self.urls[1].endswith("/files?per_page=100&page=1"))
        self.assertTrue(self.urls[2].endswith("/files?per_page=100&page=2"))

    def test_errors_incomplete_files_and_stale_revisions_are_technical_failures(self):
        for data in ([pull(), OSError("private")], [pull(), []], [pull(), [{}]],
                     [pull(), [{"filename": "a", "status": "renamed"}]], [pull(count=3001)],
                     [pull(head="different")], [pull(), [{"filename": "a"}], pull(head="new")]):
            with self.subTest(data=data):
                status, report = self.validate(data)
                self.assertEqual(status, 2)
                self.assertIn("could not validate", report)
                self.assertNotIn("private", report)

    def test_api_limit_and_file_errors_have_specific_next_steps(self):
        limited = self.validate([pull(count=3001)])[1]
        missing = self.validate([pull(), []])[1]
        self.assertIn("3,000", limited)
        self.assertIn("incomplete", missing)
        self.assertNotEqual(limited, missing)
