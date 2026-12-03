"""Tests for scripts/hangar-session-name.  Run: python scripts/test_hangar_session_name.py"""

import importlib.machinery
import importlib.util
import json
import os
import tempfile
import unittest
from pathlib import Path
from unittest import mock

HERE = Path(__file__).resolve().parent
loader = importlib.machinery.SourceFileLoader("session_name", str(HERE / "hangar-session-name"))
spec = importlib.util.spec_from_loader("session_name", loader)
hook = importlib.util.module_from_spec(spec)
loader.exec_module(hook)


def config_with(folder: Path, name: str) -> None:
    folder.mkdir(parents=True, exist_ok=True)
    panes = [{"id": "p1", "cwd": "/w", "name": name}]
    (folder / "config.json").write_text(json.dumps({"panes": panes}), encoding="utf-8")


class SavedName(unittest.TestCase):
    def test_a_profile_session_reads_the_name_its_daemon_saved(self):
        with tempfile.TemporaryDirectory() as scratch:
            profile = Path(scratch) / "profile"
            config_with(profile / "config", "CARRO EXTRA FINANCIAMIENTO")
            env = {"HANGAR_PROFILE": str(profile), "XDG_CONFIG_HOME": str(Path(scratch) / "x")}
            with mock.patch.dict(os.environ, env):
                self.assertEqual(hook.saved_name("p1"), "CARRO EXTRA FINANCIAMIENTO")
                self.assertEqual(hook.state_dir(), profile / "state")

    def test_without_a_profile_it_reads_the_usual_config(self):
        with tempfile.TemporaryDirectory() as scratch:
            config_with(Path(scratch) / "hangar", "a mano")
            env = {"HANGAR_PROFILE": "", "XDG_CONFIG_HOME": scratch}
            with mock.patch.dict(os.environ, env):
                self.assertEqual(hook.saved_name("p1"), "a mano")


class Main(unittest.TestCase):
    def test_a_named_session_keeps_its_name_whatever_the_prompt_says(self):
        with tempfile.TemporaryDirectory() as scratch:
            profile = Path(scratch) / "profile"
            config_with(profile / "config", "CARRO EXTRA FINANCIAMIENTO")
            env = {"HANGAR_PROFILE": str(profile), "HANGAR_PANE_ID": "p1"}
            renames = []
            with (
                mock.patch.dict(os.environ, env),
                mock.patch.object(hook, "payload", return_value={"prompt": "reintenta"}),
                mock.patch.object(hook, "record_session_id"),
                mock.patch.object(hook, "rename", side_effect=lambda n: renames.append(n) or True),
            ):
                self.assertEqual(hook.main(), 0)
            self.assertEqual(renames, [], "a prompt never renames a session that has a name")

    def test_a_session_that_lost_its_name_gets_it_from_its_first_prompt(self):
        with tempfile.TemporaryDirectory() as scratch:
            profile = Path(scratch) / "profile"
            config_with(profile / "config", "")
            transcript = Path(scratch) / "t.jsonl"
            entries = [
                {"type": "user", "isMeta": True, "message": {"content": "<command>x</command>"}},
                {"type": "user", "message": {"content": "buscar un carro con extra financiamiento"}},
                {"type": "user", "message": {"content": "reintenta"}},
            ]
            transcript.write_text("\n".join(json.dumps(e) for e in entries), encoding="utf-8")
            env = {"HANGAR_PROFILE": str(profile), "HANGAR_PANE_ID": "p1"}
            data = {"prompt": "reintenta", "transcript_path": str(transcript)}
            renames = []
            with (
                mock.patch.dict(os.environ, env),
                mock.patch.object(hook, "payload", return_value=data),
                mock.patch.object(hook, "record_session_id"),
                mock.patch.object(hook, "rename", side_effect=lambda n: renames.append(n) or True),
            ):
                hook.main()
            self.assertEqual(len(renames), 1)
            self.assertIn("carro", renames[0])
            self.assertNotIn("reintenta", renames[0])


class TaggedPrompts(unittest.TestCase):
    def test_a_task_notification_never_names_a_session(self):
        with tempfile.TemporaryDirectory() as scratch:
            profile = Path(scratch) / "profile"
            config_with(profile / "config", "COT-001")
            env = {"HANGAR_PROFILE": str(profile), "HANGAR_PANE_ID": "p1"}
            note = (
                "<task-notification>\n<task-id>b6qgl2bv7</task-id>\n"
                "<tool-use-id>toolu_1</tool-use-id>\n<status>completed</status>\n</task-notification>"
            )
            renames = []
            with (
                mock.patch.dict(os.environ, env),
                mock.patch.object(hook, "payload", return_value={"prompt": note}),
                mock.patch.object(hook, "record_session_id"),
                mock.patch.object(hook, "rename", side_effect=lambda n: renames.append(n) or True),
            ):
                hook.main()
            self.assertEqual(renames, [], "tagged text is not something the user asked")

    def test_tags_inside_a_prompt_do_not_reach_the_name(self):
        words = hook.task_words("revisar el login <system-reminder>task-id x</system-reminder>")
        self.assertEqual(words, "revisar login")


class FindingHangar(unittest.TestCase):
    NAME = "hangar.exe" if os.name == "nt" else "hangar"

    def program(self, folder: Path) -> Path:
        folder.mkdir(parents=True, exist_ok=True)
        path = folder / self.NAME
        path.write_text("", encoding="utf-8")
        path.chmod(0o755)
        return path

    def test_a_hangar_in_the_project_folder_never_runs(self):
        with tempfile.TemporaryDirectory() as scratch:
            project = Path(scratch) / "project"
            self.program(project)
            installed = self.program(Path(scratch) / "bin")
            path = os.pathsep.join(["", ".", "relative", str(installed.parent)])
            cwd = os.getcwd()
            os.chdir(project)
            try:
                with (
                    mock.patch.dict(os.environ, {"PATH": path}),
                    mock.patch.object(hook, "__file__", str(Path(scratch) / "x" / "hook")),
                ):
                    self.assertEqual(hook.hangar_program(), str(installed))
                with (
                    mock.patch.dict(os.environ, {"PATH": os.pathsep.join(["", "."])}),
                    mock.patch.object(hook, "__file__", str(Path(scratch) / "x" / "hook")),
                ):
                    self.assertIsNone(hook.hangar_program(), "only the project has one")
            finally:
                os.chdir(cwd)

    def test_the_hangar_beside_the_hook_comes_before_path(self):
        with tempfile.TemporaryDirectory() as scratch:
            beside = self.program(Path(scratch) / "lib")
            elsewhere = self.program(Path(scratch) / "bin")
            with (
                mock.patch.dict(os.environ, {"PATH": str(elsewhere.parent)}),
                mock.patch.object(hook, "__file__", str(beside.parent / "hangar-session-name")),
            ):
                self.assertEqual(Path(hook.hangar_program()), beside.resolve())

    def test_in_the_mac_app_it_runs_the_hangar_in_macos(self):
        with tempfile.TemporaryDirectory() as scratch:
            contents = Path(scratch) / "Hangar.app" / "Contents"
            program = self.program(contents / "MacOS")
            with (
                mock.patch.dict(os.environ, {"PATH": ""}),
                mock.patch.object(hook, "__file__", str(contents / "Resources" / "hook")),
            ):
                self.assertEqual(Path(hook.hangar_program()), program.resolve())

    def test_no_hangar_means_no_rename_and_no_error(self):
        with tempfile.TemporaryDirectory() as scratch:
            with (
                mock.patch.dict(os.environ, {"PATH": scratch}),
                mock.patch.object(hook, "__file__", str(Path(scratch) / "hook")),
            ):
                self.assertFalse(hook.rename("FS-107"))


if __name__ == "__main__":
    unittest.main()
