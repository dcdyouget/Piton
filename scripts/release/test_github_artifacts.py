import copy
from datetime import datetime, timezone
import importlib.util
from pathlib import Path
import unittest

spec = importlib.util.spec_from_file_location('metadata', Path(__file__).with_name('github-artifacts.py'))
metadata = importlib.util.module_from_spec(spec)
spec.loader.exec_module(metadata)


class SourceValidation(unittest.TestCase):
    def setUp(self):
        self.sha = 'a' * 40
        self.run = {'id': 123, 'repository': {'full_name': 'dcdyouget/Piton'},
                    'head_repository': {'full_name': 'dcdyouget/Piton'}, 'head_branch': 'main',
                    'event': 'workflow_dispatch', 'path': '.github/workflows/piton-release.yml',
                    'status': 'completed', 'conclusion': 'failure', 'head_sha': self.sha}
        self.jobs = [{'name': name, 'status': 'completed', 'conclusion': 'success'}
                     for name in ('macos', 'android')]
        self.artifacts = [{'id': i, 'name': name, 'expired': False, 'expires_at': '2030-01-01T00:00:00Z',
                          'workflow_run': {'id': 123, 'head_sha': self.sha}}
                         for i, name in enumerate(metadata.PLATFORMS, 1)]

    def validate(self, recovery=True, **kwargs):
        return metadata.validate(self.run, self.jobs, self.artifacts, 'dcdyouget/Piton', '123',
                                 '1.0.1', recovery, now=datetime(2026, 1, 1, tzinfo=timezone.utc), **kwargs)

    def test_recovers_failed_publish_without_rebuilding_and_keeps_metadata_stable(self):
        result = self.validate()
        self.assertEqual(result, self.validate())
        self.assertEqual(result['commit'], self.sha)
        self.assertEqual(result['macos_arm64_id'], '1')
        self.assertEqual(result['android_arm64_id'], '2')
        self.assertEqual(result['android_url'], 'https://github.com/dcdyouget/Piton/actions/runs/123/artifacts/2')
        self.assertEqual(result['android_expires_at'], self.artifacts[1]['expires_at'])

    def test_recovers_only_supported_artifacts_from_a_previous_workflow(self):
        expected = self.validate()
        self.jobs.append({'name': 'windows', 'status': 'completed', 'conclusion': 'failure'})
        self.artifacts.append(dict(self.artifacts[0], name='windows-x64', id=3))
        self.assertEqual(self.validate(), expected)

    def test_current_run_can_be_in_progress_but_recovery_must_be_completed(self):
        self.run['status'] = 'in_progress'
        self.validate(False, expected_sha=self.sha)
        with self.assertRaises(ValueError): self.validate()

    def test_rejects_wrong_run_identity_or_workflow(self):
        for key, value in [('id', 124), ('head_branch', 'feature'), ('event', 'push'),
                           ('path', '.github/workflows/piton-publish-existing.yml'),
                           ('repository', {'full_name': 'elsewhere/Piton'}),
                           ('head_repository', {'full_name': 'fork/Piton'})]:
            with self.subTest(key=key):
                saved = self.run[key]
                self.run[key] = value
                with self.assertRaises(ValueError): self.validate()
                self.run[key] = saved

    def test_rejects_sha_mismatch(self):
        with self.assertRaises(ValueError): self.validate(False, expected_sha='b' * 40)

    def test_rejects_failed_missing_or_duplicate_platform_job(self):
        original = copy.deepcopy(self.jobs)
        for jobs in [original[1:], original[:-1], original + [original[0]],
                     [dict(job, conclusion='failure') for job in original]]:
            self.jobs = jobs
            with self.assertRaises(ValueError): self.validate()

    def test_rejects_missing_duplicate_or_expired_artifacts(self):
        original = copy.deepcopy(self.artifacts)
        for artifacts in [original[1:], original[:-1], original + [original[0]],
                          [dict(item, expired=True) for item in original],
                          [dict(item, expires_at='2025-01-01T00:00:00Z') for item in original]]:
            self.artifacts = artifacts
            with self.assertRaises(ValueError): self.validate()

    def test_rejects_artifact_source_mismatch(self):
        self.artifacts[0]['workflow_run']['head_sha'] = 'b' * 40
        with self.assertRaises(ValueError): self.validate()

    def test_rejects_output_injection(self):
        self.artifacts[1]['expires_at'] = '2030-01-01T00:00:00Z\nevil=value'
        with self.assertRaises(ValueError): self.validate()


if __name__ == '__main__':
    unittest.main()
