#!/usr/bin/env python3
"""Validate the ISO ledger, collect reproducible test evidence, and enforce completion.
No third-party Python dependencies. Test execution never promotes normative status.
"""
import argparse
import collections
import datetime
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
LEDGER = ROOT / 'conformance/requirements.json'
PROFILES = {'debug', 'release'}
DOCUMENTS = {'iso-1995', 'cor-2007', 'cor-2012', 'cor-2017'}
AREAS = {'compliance', 'syntax', 'semantics', 'builtins', 'arithmetic', 'corrigenda'}
STATUSES = {'unreviewed', 'missing', 'implemented', 'tested', 'verified', 'not_applicable'}


def git(*args):
    return subprocess.check_output(['git', *args], cwd=ROOT).decode().strip()


def fingerprint():
    # Includes staged, unstaged and untracked source; ignores build/report output.
    names = subprocess.check_output(['git', 'ls-files', '-z', '--cached', '--others', '--exclude-standard'], cwd=ROOT).decode().split('\0')
    digest = hashlib.sha256()
    for name in sorted(set(filter(None, names))):
        path = ROOT / name
        if path.is_file():
            digest.update(name.encode() + b'\0' + path.read_bytes() + b'\0')
    return digest.hexdigest()


def require(condition, message):
    if not condition:
        raise ValueError(message)


def ledger_digest(data):
    return hashlib.sha256(json.dumps(data, sort_keys=True).encode()).hexdigest()


def reviewed(review):
    return isinstance(review, dict) and all(review.get(k) for k in ('reviewer', 'date', 'evidence'))



def validate_work_inventory(data, root=ROOT):
    work = data.get('work_inventory')
    if work is None:
        return  # Older ledger versions remain readable.
    require(work.get('version') == 1, 'unsupported work inventory version')
    require(type(work.get('normative_reconciliation_complete')) is bool,
            'work reconciliation status must be boolean')
    require(work.get('scope') and work.get('sources') and work.get('common_acceptance') and work.get('items'),
            'work inventory needs scope, sources and items')
    requirements = {r['id']: r for r in data['requirements']}
    ids = set()
    parents = set()
    for item in work['items']:
        wid = item['id']
        require(wid not in ids, f'duplicate work item: {wid}')
        ids.add(wid)
        require(item.get('status') in {'pending', 'in_progress', 'closed'}, f'{wid}: invalid work status')
        require(item.get('priority') in {1, 2, 3}, f'{wid}: invalid work priority')
        require(item.get('scope') and item.get('area') and item.get('acceptance'), f'{wid}: missing work scope or acceptance')
        require(item.get('references'), f'{wid}: missing work references')
        for ref in item['references']:
            require(ref['document'] in DOCUMENTS and ref['clause'], f'{wid}: invalid work reference')
        require(item.get('parent_requirements') and set(item['parent_requirements']) <= requirements.keys(),
                f'{wid}: invalid parent requirements')
        parents.update(item['parent_requirements'])
        for path in item['implementation']:
            require((root / path).is_file(), f'{wid}: missing work implementation {path}')
        for target in item['candidate_test_targets']:
            require((root / 'tests' / (target + '.rs')).is_file(), f'{wid}: missing candidate target {target}')
        if item['status'] == 'closed':
            require(reviewed(item.get('closure')), f'{wid}: closure needs review evidence')
            require(item['closure'].get('requirements') and
                    set(item['closure']['requirements']) <= requirements.keys(), f'{wid}: closure needs mapped requirements')
    audits = {r['id'] for r in data['requirements'] if r['status'] == 'unreviewed'}
    require(audits <= parents, 'unreviewed requirements need work inventory coverage')
    if work['normative_reconciliation_complete']:
        require(all(x['review_complete'] for x in data['documents']),
                'work reconciliation needs complete document audits')
    if data['inventory_complete']:
        require(work['normative_reconciliation_complete'], 'complete inventory needs work reconciliation')


def validate(data, root=ROOT):
    require(data.get('schema_version') == 1, 'unsupported schema_version')
    require(isinstance(data.get('inventory_complete'), bool), 'inventory_complete must be boolean')
    require({x['id'] for x in data['documents']} == DOCUMENTS, 'all four target documents required')
    require({x['id'] for x in data['areas']} == AREAS, 'all audit areas required')
    for item in data['documents'] + data['areas']:
        require(type(item.get('review_complete')) is bool, 'review_complete must be boolean')
        if item['review_complete']:
            require(reviewed(item.get('review')), f"{item['id']}: completed review needs evidence")
    if data['inventory_complete']:
        require(all(x['review_complete'] for x in data['documents'] + data['areas']), 'inventory completeness needs complete document and area audits')
    require(set(data['required_profiles']) == PROFILES, 'debug and release evidence required')
    require(bool(data['supported_platforms']), 'declare supported platforms')
    ids = set()
    for req in data['requirements']:
        rid = req['id']
        require(rid not in ids, f'duplicate requirement: {rid}')
        ids.add(rid)
        require(req['status'] in STATUSES, f'{rid}: invalid status')
        require(req.get('behavior') and req.get('references'), f'{rid}: behavior and references required')
        for ref in req['references']:
            require(ref['document'] in DOCUMENTS and ref['clause'], f'{rid}: invalid reference')
        for path in req['implementation']:
            require((root / path).is_file(), f'{rid}: missing implementation {path}')
        tests = req['tests']
        require(len(tests) == len({(t['target'], t['name']) for t in tests}), f'{rid}: duplicate tests')
        for test in tests:
            path = root / 'tests' / (test['target'] + '.rs')
            require(path.is_file(), f'{rid}: missing target {path}')
            source = path.read_text()
            require(re.search(r'#\[test\]\s*(?:#\[[^\]]+\]\s*)*fn\s+' + re.escape(test['name']) + r'\s*\(', source), f'{rid}: missing test {test["name"]}')
        if req['status'] in {'implemented', 'tested', 'verified'}:
            require(bool(req['implementation']), f'{rid}: implementation required')
        if req['status'] in {'tested', 'verified'}:
            require(bool(tests), f'{rid}: tests required')
        if req['status'] in {'verified', 'not_applicable'}:
            require(reviewed(req.get('review')), f'{rid}: normative review required')
            require(req['review'].get('normative') is True, f'{rid}: supplemental references are not normative review')
        if req['status'] == 'not_applicable':
            require(req.get('exclusion_reason'), f'{rid}: explain exclusion')
    require(bool(ids), 'empty requirements inventory')
    validate_work_inventory(data, root)
    for suite in data['independent_suites']:
        require(suite['source'] and suite['revision'] and suite['scope'], 'independent provenance required')
        require(type(suite['complete']) is bool, 'suite complete must be boolean')
        require(set(suite['requirements']) <= ids and suite['requirements'], 'independent requirements required')
    for gap in data['deviations']:
        require(gap['requirements'] and set(gap['requirements']) <= ids, 'deviation needs valid requirements')
        require(gap['state'] in {'open', 'resolved'}, 'invalid deviation state')
        if gap['state'] == 'resolved':
            require(gap.get('resolution'), 'resolved deviation needs explanation')


def parse_test_results(text):
    # Horizontal whitespace only: \s would swallow the next test's line.
    return dict(re.findall(r'^test ([\w:]+) \.\.\. (ok|FAILED|ignored)(?:[ \t,].*)?$', text, re.MULTILINE))


def collect(data, output):
    output.mkdir(parents=True, exist_ok=True)
    before = fingerprint()
    result = {'schema_version': 1, 'fingerprint': before, 'ledger_digest': ledger_digest(data), 'commit': git('rev-parse', 'HEAD'),
              'dirty': bool(git('status', '--porcelain')), 'platform': sys.platform + '-' + platform.machine(),
              'toolchain': subprocess.check_output(['rustc', '-Vv']).decode(),
              'timestamp': datetime.datetime.now(datetime.timezone.utc).isoformat(),
              'environment': {k: v for k, v in os.environ.items() if k.startswith('LAM_')}, 'runs': []}
    targets = sorted({t['target'] for r in data['requirements'] for t in r['tests']})
    for profile in data['required_profiles']:
        for target in targets:
            cmd = ['cargo', 'test'] + (['--release'] if profile == 'release' else []) + ['--test', target, '--', '--test-threads=1']
            print(f'Running {profile}/{target}', flush=True)
            log_path = output / f'{profile}-{target}.log'
            timed_out = False
            with log_path.open('w') as log:
                try:
                    run = subprocess.run(cmd, cwd=ROOT, stdout=log, stderr=subprocess.STDOUT, timeout=600)
                    code = run.returncode
                except subprocess.TimeoutExpired:
                    code, timed_out = -1, True
            text = log_path.read_text()
            tests = parse_test_results(text)
            result['runs'].append({'profile': profile, 'target': target, 'command': cmd,
                                  'returncode': code, 'timeout': timed_out, 'tests': tests, 'log': str(log_path)})
    result['regression_runs'] = []
    for profile in data['required_profiles']:
        cmd = ['cargo', 'test'] + (['--release'] if profile == 'release' else []) + ['--quiet']
        print(f'Running full regression suite ({profile})', flush=True)
        log_path = output / f'full-{profile}.log'
        with log_path.open('w') as log:
            try:
                run = subprocess.run(cmd, cwd=ROOT, stdout=log, stderr=subprocess.STDOUT, timeout=600)
                code = run.returncode
            except subprocess.TimeoutExpired:
                code = -1
        summaries = re.findall(r'test result: (\w+)\. (\d+) passed; (\d+) failed; (\d+) ignored', log_path.read_text())
        result['regression_runs'].append(dict(profile=profile, command=cmd, returncode=code,
            passed=sum(int(x[1]) for x in summaries), failed=sum(int(x[2]) for x in summaries),
            ignored=sum(int(x[3]) for x in summaries), log=str(log_path)))
    require(before == fingerprint(), 'source changed during collection; discard evidence and rerun')
    (output / 'evidence.json').write_text(json.dumps(result, indent=2) + '\n')
    return result


def report(data, evidence, current):
    valid = [e for e in evidence if e.get('fingerprint') == current and e.get('schema_version') == 1 and e.get('ledger_digest') == ledger_digest(data)]
    reasons = []
    work_items = data.get('work_inventory', {}).get('items', [])
    pending_work = [w for w in work_items if w['status'] != 'closed']
    if pending_work:
        reasons.append(f'Work inventory has {len(pending_work)} unclosed tasks.')
    if not data['inventory_complete']:
        reasons.append('Requirement inventory is incomplete; global denominator unknown.')
    for item in data['areas'] + data['documents']:
        if not item['review_complete']:
            reasons.append(f"Review incomplete: {item['id']}")
    if not data['independent_suites'] or any(not s['complete'] for s in data['independent_suites']):
        reasons.append('Independent conformance suite coverage is incomplete.')
    open_gaps = [x['id'] for x in data['deviations'] if x['state'] == 'open']
    if open_gaps:
        reasons.append('Open deviations: ' + ', '.join(open_gaps))
    if len(valid) != len(evidence):
        reasons.append('Stale or unsupported evidence supplied.')
    regression_ok = set()
    for ev in valid:
        if all(any(r['profile']==p and r['returncode']==0 and r['passed']>0 and r['failed']==0 and r['ignored']==0
                   for r in ev.get('regression_runs', [])) for p in data['required_profiles']):
            regression_ok.add(ev['platform'])
    if not set(data['supported_platforms']) <= regression_ok:
        reasons.append('Full debug/release regression evidence missing or failing for required platforms.')
    records = []
    for req in data['requirements']:
        passed_on = []
        for ev in valid:
            if req['tests'] and all(any(run['profile'] == profile and run['target'] == test['target']
                      and run['returncode'] == 0 and not run['timeout'] and run['tests'].get(test['name']) == 'ok'
                      for run in ev['runs']) for profile in data['required_profiles'] for test in req['tests']):
                passed_on.append(ev['platform'])
        required_pass = set(data['supported_platforms']) <= set(passed_on)
        complete = req['status'] == 'not_applicable' or (req['status'] == 'verified' and required_pass)
        if not complete:
            reasons.append(f"{req['id']}: " + ('normative verification pending' if req['status'] != 'verified' else 'required platform/profile evidence missing'))
        records.append({'id': req['id'], 'status': req['status'], 'passed_on': sorted(set(passed_on)), 'complete': complete})
    bad_runs = [f"{e['platform']}/{r['profile']}/{r['target']}" for e in valid for r in e['runs']
                if r['returncode'] or r['timeout'] or any(s != 'ok' for s in r['tests'].values())]
    if bad_runs:
        reasons.append('Failed or skipped test execution: ' + ', '.join(bad_runs))
    applied = [r for r in records if r['status'] != 'not_applicable']
    if not applied:
        reasons.append('No applicable requirements inventoried.')
    verified = sum(r['complete'] for r in applied)
    local_platform = sys.platform + '-' + platform.machine()
    local_test_gate = local_platform in regression_ok and all(not req['tests'] or local_platform in rec['passed_on']
        for req, rec in zip(data['requirements'], records))
    return {'local_test_gate': {'platform': local_platform, 'passed': local_test_gate, 'scope': 'mapped tests and full regressions, not normative compliance'},
            'inventory_version': data['inventory_version'], 'fingerprint': current,
            'work_inventory': {'total': len(work_items), 'closed': len(work_items)-len(pending_work),
                'by_area': dict(collections.Counter(w['area'] for w in work_items)),
                'items': work_items},
            'complete': not reasons, 'global_verified_percent': round(100*verified/len(applied), 2) if data['inventory_complete'] and applied else None,
            'tracked_requirements': len(records), 'tracked_with_current_passing_evidence': sum(bool(r['passed_on']) for r in records),
            'normatively_verified': verified, 'status_counts': dict(collections.Counter(r['status'] for r in records)),
             'open_deviations': open_gaps, 'blocking_reasons': reasons, 'requirements': records,
            'inventory_audits': {'complete': sum(x['review_complete'] for x in data['areas'] + data['documents']), 'total': len(data['areas'])+len(data['documents'])},
            'regression_passing_platforms': sorted(regression_ok),
            'independent_suites': [dict(id=s['id'], complete=s['complete'], tracked_cases=len(s['requirements']),
                cases_with_current_passing_evidence=sum(bool(r['passed_on']) for r in records if r['id'] in s['requirements'])) for s in data['independent_suites']],
            'evidence_runs': [{k: e[k] for k in ('commit', 'dirty', 'platform', 'timestamp', 'toolchain')} for e in valid]}


def markdown(result):
    percent = result['global_verified_percent']
    lines = ['# ISO conformance report', '', '**' + ('Completion gate passed.' if result['complete'] else 'NOT COMPLETE.') + '**', '',
             f"Inventory version: {result['inventory_version']}",
             f"Global verified compliance: {str(percent)+'%' if percent is not None else 'unknown — inventory incomplete'}",
             f"Tracked requirements: {result['tracked_requirements']}; passing current evidence on at least one platform: {result['tracked_with_current_passing_evidence']}; normatively verified on required platforms: {result['normatively_verified']}.",
             '', 'Passing tests do not establish normative verification. This is not certification.', '',
             '| Requirement | Declared status | Current passing platforms (debug + release) | Complete |', '|---|---|---|---|']
    lines += [f"| {r['id']} | {r['status']} | {', '.join(r['passed_on']) or 'none'} | {r['complete']} |" for r in result['requirements']]
    lines += ['', 'Local test gate: '+json.dumps(result['local_test_gate']), '', 'Inventory audits: '+str(result['inventory_audits']), 'Full regression passing platforms: '+(', '.join(result['regression_passing_platforms']) or 'none'), 'Independent subsets: '+json.dumps(result['independent_suites']), '']
    lines += ['', '## Completion blockers', ''] + ['- ' + reason for reason in result['blocking_reasons']]
    work = result['work_inventory']
    lines += ['', '## Work inventory', '',
              f"{work['closed']}/{work['total']} tasks closed. Tasks are audit work, not missing features or a compliance percentage.", '',
              '| Task | Area | Priority | Status | Scope |', '|---|---|---|---|---|']
    lines += [f"| {w['id']} | {w['area']} | {w['priority']} | {w['status']} | {w['scope'].replace('|', '&#124;')} |" for w in work['items']]
    lines += ['', '## Run provenance', '', '```json', json.dumps(result['evidence_runs'], indent=2), '```', '']
    return '\n'.join(lines)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--ledger', type=Path, default=LEDGER)
    parser.add_argument('--output', type=Path, default=ROOT / 'target/conformance')
    parser.add_argument('--evidence', type=Path, action='append', default=[])
    parser.add_argument('--run', action='store_true')
    parser.add_argument('--require-complete', action='store_true')
    parser.add_argument('--require-local-tests', action='store_true', help='require current host test evidence without claiming ISO completion')
    args = parser.parse_args()
    data = json.loads(args.ledger.read_text())
    validate(data)
    evidence = [json.loads(p.read_text()) for p in args.evidence]
    if args.run:
        evidence.append(collect(data, args.output))
    result = report(data, evidence, fingerprint())
    args.output.mkdir(parents=True, exist_ok=True)
    (args.output / 'report.json').write_text(json.dumps(result, indent=2) + '\n')
    (args.output / 'report.md').write_text(markdown(result))
    print(f"{result['tracked_with_current_passing_evidence']}/{result['tracked_requirements']} tracked requirements have current passing evidence; completion: {result['complete']}")
    # Normal CI enforces execution health, not a false claim of completion.
    if args.run and any(r['returncode'] or r['timeout'] or not r['tests'] or any(v != 'ok' for v in r['tests'].values()) for r in evidence[-1]['runs']):
        return 1
    if args.run and any(r['returncode'] or not r['passed'] or r['failed'] or r['ignored'] for r in evidence[-1]['regression_runs']):
        return 1
    current_run = report(data, evidence[-1:], fingerprint()) if args.run else result
    if args.run and any(req['tests'] and not any(r['id'] == req['id'] and r['passed_on'] for r in current_run['requirements']) for req in data['requirements']):
        return 1
    return int((args.require_complete and not result['complete']) or (args.require_local_tests and not result['local_test_gate']['passed']))


if __name__ == '__main__':
    try:
        sys.exit(main())
    except (ValueError, KeyError, OSError) as error:
        print(f'Conformance error: {error}', file=sys.stderr)
        sys.exit(2)
