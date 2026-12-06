#!/usr/bin/env python3
"""Validate a trusted Piton build run and expose its existing artifact metadata.

urllib uses the runner's HTTP(S)_PROXY environment; no permanent GitHub token or
Node fetch proxy configuration is needed. Only api.github.com receives the token.
"""
import argparse
from datetime import datetime, timezone
import json
import os
import re
import urllib.request

PLATFORMS = ('macos-arm64', 'windows-x64', 'android-arm64')


def require(condition, message):
    if not condition:
        raise ValueError(message)


def validate(run, jobs, artifacts, repo, run_id, version, recovery, expected_sha=None, now=None):
    now = now or datetime.now(timezone.utc)
    require(repo == 'dcdyouget/Piton', 'Only the Piton repository is supported')
    require(re.fullmatch(r'[1-9][0-9]*', run_id), 'Invalid source run ID')
    require(re.fullmatch(r'[0-9]+\.[0-9]+\.[0-9]+', version), 'Version must be x.y.z')
    require(run.get('id') == int(run_id), 'Source run ID mismatch')
    for field in ('repository', 'head_repository'):
        require(run.get(field, {}).get('full_name') == repo, 'Source repository mismatch')
    require(run.get('head_branch') == 'main', 'Source must be from main')
    require(run.get('event') == 'workflow_dispatch', 'Source must be manually dispatched')
    require(run.get('path') == '.github/workflows/piton-release.yml', 'Source must be the original build workflow')
    require(run.get('status') == 'completed' if recovery else run.get('status') in ('in_progress', 'completed'), 'Source run is not ready')
    sha = run.get('head_sha', '')
    require(re.fullmatch(r'[0-9a-f]{40}', sha), 'Invalid source SHA')
    require(expected_sha is None or sha == expected_sha, 'Source SHA mismatch')
    for name in ('macos', 'windows', 'android'):
        matches = [job for job in jobs if job.get('name') == name]
        require(len(matches) == 1 and matches[0].get('status') == 'completed' and matches[0].get('conclusion') == 'success', f'{name} build must have succeeded')
    selected = {}
    for name in PLATFORMS:
        matches = [item for item in artifacts if item.get('name') == name]
        require(len(matches) == 1, f'Expected exactly one {name} artifact')
        item = matches[0]
        require(type(item.get('id')) is int and item['id'] > 0, 'Invalid artifact ID')
        require(item.get('expired') is False, f'{name} artifact expired')
        expires = item.get('expires_at', '')
        require(isinstance(expires, str) and re.fullmatch(r'\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d{3})?Z', expires), 'Invalid artifact expiry')
        require(datetime.fromisoformat(expires.replace('Z', '+00:00')) > now, f'{name} artifact expired')
        workflow_run = item.get('workflow_run', {})
        require(workflow_run.get('id') == int(run_id) and workflow_run.get('head_sha') == sha, 'Artifact source mismatch')
        selected[name] = item
    android = selected['android-arm64']
    return {
        'commit': sha,
        'version': version,
        'source_run_id': run_id,
        'android_url': f"https://github.com/{repo}/actions/runs/{run_id}/artifacts/{android['id']}",
        'android_expires_at': android['expires_at'],
        **{name.replace('-', '_') + '_id': str(item['id']) for name, item in selected.items()},
    }


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        raise ValueError('GitHub API redirect refused')


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--recovery', action='store_true')
    args = parser.parse_args()
    require(os.environ.get('GITHUB_REF') == 'refs/heads/main', 'Publisher must run on main')
    repo = os.environ['GITHUB_REPOSITORY']
    run_id = os.environ['SOURCE_RUN_ID']
    require(repo == 'dcdyouget/Piton' and re.fullmatch(r'[1-9][0-9]*', run_id), 'Invalid API source')
    token = os.environ['GH_TOKEN']
    require(bool(token), 'GitHub job token is required')
    opener = urllib.request.build_opener(NoRedirect())

    def get(path):
        request = urllib.request.Request('https://api.github.com/repos/' + repo + path,
            headers={'Authorization': 'Bearer ' + token, 'Accept': 'application/vnd.github+json',
                     'X-GitHub-Api-Version': '2022-11-28', 'User-Agent': 'Piton-release-metadata'})
        with opener.open(request, timeout=45) as response:
            return json.load(response)

    def pages(kind, extra=''):
        result = []
        for page in range(1, 101):
            data = get(f'/actions/runs/{run_id}/{kind}?per_page=100&page={page}{extra}')
            items = data[kind]
            require(isinstance(items, list), 'Malformed GitHub API collection')
            result.extend(items)
            if len(items) < 100:
                return result
        raise ValueError('GitHub API pagination limit exceeded')

    result = validate(get('/actions/runs/' + run_id), pages('jobs', '&filter=latest'), pages('artifacts'),
        repo, run_id, os.environ['RELEASE_VERSION'], args.recovery,
        None if args.recovery else os.environ['RELEASE_COMMIT'])
    with open(os.environ['GITHUB_OUTPUT'], 'a', encoding='utf-8') as output:
        for key, value in result.items():
            output.write(f'{key}={value}\n')
    print('Validated original build run, successful platform jobs and three unexpired artifacts.')


if __name__ == '__main__':
    main()
