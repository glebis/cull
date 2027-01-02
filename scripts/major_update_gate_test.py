"""Contract tests for the qualification runner, using no real apps or catalogs."""
import importlib.util
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location("gate", Path(__file__).with_name("major-update-gate.py"))
gate = importlib.util.module_from_spec(spec)
spec.loader.exec_module(gate)


class GateTest(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.out = Path(self.temp.name).resolve()
        self.current = {"sha": "a" * 40, "version": "0.7.0"}
        self.digest = "b" * 64
        self.auto = {"schema": gate.SCHEMA, **self.current, "status": "automated-passed", "automated": []}
        self.manual = {"schema": gate.SCHEMA, **self.current, "artifact_sha256": self.digest, "checks": []}
        for name, command in gate.AUTOMATED:
            log = self.out / (name + ".log")
            log.write_text("test-only synthetic proof")
            self.auto["automated"].append({"id": name, "command": list(command), "status": "passed",
                                           "exit_code": 0, "log": log.name, "sha256": gate.sha256(log)})
        for name in gate.MANUAL:
            artifact = self.out / (name + ".txt")
            artifact.write_text("test-only synthetic evidence")
            self.manual["checks"].append({"id": name, "status": "passed", "reviewer": "test fixture",
                                          "tested_at": "2026-01-01T00:00:00+00:00", "observation": "test fixture",
                                          "artifact": artifact.name, "sha256": gate.sha256(artifact),
                                          "candidate_artifact_sha256": self.digest, "isolated_fixture": True})

    def tearDown(self):
        self.temp.cleanup()

    def verify(self):
        (self.out / "automated.json").write_text(json.dumps(self.auto))
        (self.out / "manual.json").write_text(json.dumps(self.manual))
        return gate.validate(self.out, self.current)

    def test_file_and_proof_export_are_required_independently(self):
        required = dict(gate.AUTOMATED)
        self.assertEqual(required["browser-file-export"], ("python3", "tests/e2e/file_export.py"))
        self.assertEqual(required["browser-proof-export"], ("python3", "tests/e2e/proof_export.py"))
        self.auto["automated"] = [s for s in self.auto["automated"] if s["id"] != "browser-file-export"]
        with self.assertRaisesRegex(ValueError, "Missing or repeated"):
            self.verify()

    def test_completeness_only_not_release_authorization(self):
        result = self.verify()
        self.assertEqual(result["state"], "ready-for-release-review")
        self.assertEqual(result["automated_checks"], len(gate.AUTOMATED))
        self.assertIn("No publication authorized", result["note"])

    def test_automated_only_is_not_complete(self):
        self.manual["checks"][0]["status"] = "pending"
        with self.assertRaisesRegex(ValueError, "pending/failed"):
            self.verify()

    def test_failed_or_missing_or_duplicate_steps_block(self):
        self.auto["automated"][0]["exit_code"] = 1
        with self.assertRaisesRegex(ValueError, "Missing/failed"):
            self.verify()
        self.auto["automated"][0]["exit_code"] = 0
        self.auto["automated"][0] = self.auto["automated"][1]
        with self.assertRaisesRegex(ValueError, "repeated"):
            self.verify()

    def test_mismatch_and_changed_artifact_block(self):
        self.manual["sha"] = "c" * 40
        with self.assertRaisesRegex(ValueError, "does not match"):
            self.verify()
        self.manual["sha"] = self.current["sha"]
        step = self.manual["checks"][0]
        step["candidate_artifact_sha256"] = "d" * 64
        with self.assertRaisesRegex(ValueError, "pending/failed"):
            self.verify()
        step["candidate_artifact_sha256"] = self.digest
        (self.out / step["artifact"]).write_text("different")
        with self.assertRaisesRegex(ValueError, "changed"):
            self.verify()

    def test_manual_evidence_cannot_escape_directory(self):
        self.manual["checks"][0]["artifact"] = "../elsewhere"
        with self.assertRaisesRegex(ValueError, "Unsafe"):
            self.verify()

    def test_inherited_skip_and_profile_are_removed(self):
        with patch.dict("os.environ", {"CULL_E2E_ONLY": "none", "CULL_E2E_URL": "https://example.com",
                                       "CULL_PREFLIGHT_DRY_RUN": "1", "CULL_NATIVE_SMOKE_SKIP_BUILD": "1",
                                       "CULL_NATIVE_SMOKE_APP": "/Applications/Cull.app",
                                       "CARGO_TARGET_DIR": "/shared", "CFFIXED_USER_HOME": "/real-home",
                                       "TAURI_SIGNING_PRIVATE_KEY": "fixture"}):
            env = gate.environment(self.out, Path("/browser"))
        for key in ("CULL_E2E_ONLY", "CULL_E2E_URL", "CULL_PREFLIGHT_DRY_RUN", "CULL_NATIVE_SMOKE_SKIP_BUILD",
                    "CULL_NATIVE_SMOKE_APP", "CFFIXED_USER_HOME", "TAURI_SIGNING_PRIVATE_KEY"):
            self.assertNotIn(key, env)
        self.assertEqual(env["CARGO_TARGET_DIR"], str(gate.ROOT / "src-tauri/target"))

    def test_platform_and_isolation_required_before_any_run(self):
        args = type("Args", (), {"isolated_mac": False})()
        with self.assertRaisesRegex(ValueError, "disposable"):
            gate.run(args)


if __name__ == "__main__":
    unittest.main()
