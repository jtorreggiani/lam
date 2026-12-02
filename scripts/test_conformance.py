"""Adversarial tests for the completion gate; no cargo subprocesses needed."""
import copy
import json
from pathlib import Path
import unittest
import conformance as c


class GateTests(unittest.TestCase):
    def setUp(self):
        self.data = json.loads(c.LEDGER.read_text())
        self.current = 'source-digest'

    def evidence(self, data=None):
        data = data or self.data
        tests = {}
        for req in data['requirements']:
            for test in req['tests']:
                tests.setdefault(test['target'], {})[test['name']] = 'ok'
        return dict(schema_version=1, fingerprint=self.current, ledger_digest=c.ledger_digest(data),
                    commit='commit', dirty=False, platform='linux-x86_64', timestamp='now', toolchain='fixture',
                    regression_runs=[dict(profile=p, returncode=0, passed=1, failed=0, ignored=0) for p in data['required_profiles']],
                    runs=[dict(profile=p, target=t, returncode=0, timeout=False, tests=names.copy())
                          for p in data['required_profiles'] for t, names in tests.items()])

    def complete_fixture(self):
        # A synthetic reviewed inventory, not a claim about the actual standard.
        d=copy.deepcopy(self.data)
        d.pop('work_inventory', None)  # Synthetic legacy ledger fixture.
        d['requirements']=[next(r for r in d['requirements'] if r['tests'])]
        d['requirements'][0]['status']='verified'
        review=dict(reviewer='test-only',date='2026-12-01',evidence='synthetic',normative=True)
        d['requirements'][0]['review']=review
        for x in d['documents']+d['areas']:
            x.update(review_complete=True,review=review)
        d['inventory_complete']=True
        d['supported_platforms']=['linux-x86_64']
        d['deviations']=[]
        for suite in d['independent_suites']:
            suite.update(complete=True,requirements=[d['requirements'][0]['id']])
        return d

    def test_work_inventory_rejects_duplicate_and_dangling_items(self):
        work = self.data['work_inventory']
        work['items'].append(copy.deepcopy(work['items'][0]))
        with self.assertRaisesRegex(ValueError, 'duplicate work item'):
            c.validate(self.data)
        work['items'].pop()
        work['items'][0]['parent_requirements'] = ['missing']
        with self.assertRaisesRegex(ValueError, 'invalid parent requirements'):
            c.validate(self.data)

    def test_work_inventory_rejects_unmapped_audits(self):
        work = self.data['work_inventory']
        work['items'] = [w for w in work['items'] if 'audit.syntax' not in w['parent_requirements']]
        with self.assertRaisesRegex(ValueError, 'work inventory coverage'):
            c.validate(self.data)

    def test_work_closure_requires_evidence_and_valid_requirement_links(self):
        item = self.data['work_inventory']['items'][0]
        item['status'] = 'closed'
        with self.assertRaisesRegex(ValueError, 'closure needs review evidence'):
            c.validate(self.data)
        item['closure'] = dict(reviewer='test', date='today', evidence='fixture', requirements=['missing'])
        with self.assertRaisesRegex(ValueError, 'closure needs mapped requirements'):
            c.validate(self.data)

    def test_work_reconciliation_cannot_bypass_document_audits(self):
        self.data['work_inventory']['normative_reconciliation_complete'] = True
        with self.assertRaisesRegex(ValueError, 'work reconciliation needs complete document audits'):
            c.validate(self.data)

    def test_pending_work_blocks_otherwise_complete_fixture(self):
        d = self.complete_fixture()
        item = copy.deepcopy(self.data['work_inventory']['items'][0])
        item['parent_requirements'] = [d['requirements'][0]['id']]
        d['work_inventory'] = dict(version=1, scope='synthetic', sources=['fixture'], common_acceptance=['fixture'],
                                   normative_reconciliation_complete=True, items=[item])
        c.validate(d)
        report = c.report(d, [self.evidence(d)], self.current)
        self.assertFalse(report['complete'])
        self.assertEqual(report['work_inventory']['total'], 1)
        self.assertIn('Work inventory has 1 unclosed tasks.', report['blocking_reasons'])
        item.update(status='closed', closure=dict(reviewer='test', date='today', evidence='fixture',
                                                 requirements=[d['requirements'][0]['id']]))
        c.validate(d)
        self.assertTrue(c.report(d, [self.evidence(d)], self.current)['complete'])

    def test_consecutive_execution_results_are_all_recorded(self):
        text = "test first ... ok\ntest second ... ok\ntest third ... ignored, reason\ntest fourth ... FAILED\n"
        self.assertEqual(c.parse_test_results(text), dict(first='ok',second='ok',third='ignored',fourth='FAILED'))

    def test_local_tests_do_not_imply_normative_completion(self):
        ev=self.evidence();ev['platform']=c.sys.platform+'-'+c.platform.machine()
        result=c.report(self.data,[ev],self.current)
        self.assertTrue(result['local_test_gate']['passed'])
        self.assertFalse(result['complete'])
        result=c.report(self.data,[],self.current)
        self.assertFalse(result['local_test_gate']['passed'])

    def test_real_ledger_validates(self):
        c.validate(self.data)

    def test_all_tests_passing_cannot_complete_partial_inventory(self):
        r=c.report(self.data,[self.evidence()],self.current)
        self.assertFalse(r['complete'])
        self.assertIsNone(r['global_verified_percent'])
        self.assertEqual(r['normatively_verified'],0)
        self.assertGreater(r['tracked_with_current_passing_evidence'],0)

    def test_verified_requires_normative_review(self):
        self.data['requirements'][0]['status']='verified'
        with self.assertRaisesRegex(ValueError,'normative review'):
            c.validate(self.data)

    def test_complete_inventory_requires_all_document_audits(self):
        self.data['inventory_complete']=True
        with self.assertRaisesRegex(ValueError,'document and area audits'):
            c.validate(self.data)

    def test_duplicate_ids_rejected(self):
        self.data['requirements'].append(self.data['requirements'][0])
        with self.assertRaisesRegex(ValueError,'duplicate requirement'):
            c.validate(self.data)

    def test_dangling_test_rejected(self):
        self.data['requirements'][0]['tests'][0]['name']='nonexistent'
        with self.assertRaisesRegex(ValueError,'missing test'):
            c.validate(self.data)

    def test_stale_source_and_ledger_evidence_rejected(self):
        for key in ['fingerprint','ledger_digest']:
            ev=self.evidence();ev[key]='stale'
            r=c.report(self.data,[ev],self.current)
            self.assertEqual(r['tracked_with_current_passing_evidence'],0)
            self.assertFalse(r['complete'])

    def test_synthetic_completion_requires_both_profiles_on_supported_platform(self):
        d=self.complete_fixture();c.validate(d);ev=self.evidence(d)
        self.assertTrue(c.report(d,[ev],self.current)['complete'])
        for profile in ['debug','release']:
            partial=copy.deepcopy(ev)
            partial['runs']=[r for r in partial['runs'] if r['profile']!=profile]
            self.assertFalse(c.report(d,[partial],self.current)['complete'])
        ev['platform']='unlisted-platform'
        self.assertFalse(c.report(d,[ev],self.current)['complete'])

    def test_failed_skipped_missing_timeout_or_nonzero_execution_blocks_completion(self):
        d=self.complete_fixture()
        for failure in ['FAILED','ignored','missing','timeout','exit']:
            ev=self.evidence(d);run=ev['runs'][0];name=next(iter(run['tests']))
            if failure=='missing': del run['tests'][name]
            elif failure=='timeout': run['timeout']=True
            elif failure=='exit': run['returncode']=1
            else: run['tests'][name]=failure
            self.assertFalse(c.report(d,[ev],self.current)['complete'],failure)

    def test_open_deviation_and_incomplete_independent_suite_block_completion(self):
        for kind in ['gap','external']:
            d=self.complete_fixture()
            if kind=='gap': d['deviations']=[dict(id='unfixed',state='open',requirements=[d['requirements'][0]['id']])]
            else: d['independent_suites'][0]['complete']=False
            self.assertFalse(c.report(d,[self.evidence(d)],self.current)['complete'])

    def test_full_regression_evidence_is_required(self):
        d=self.complete_fixture();ev=self.evidence(d)
        ev['regression_runs']=[]
        self.assertFalse(c.report(d,[ev],self.current)['complete'])
        ev=self.evidence(d);ev['regression_runs'][0]['failed']=1
        self.assertFalse(c.report(d,[ev],self.current)['complete'])

    def test_missing_all_evidence_blocks_verified_requirements(self):
        d=self.complete_fixture()
        self.assertFalse(c.report(d,[],self.current)['complete'])

    def test_not_applicable_requires_justification(self):
        d=self.complete_fixture();d['requirements'][0]['status']='not_applicable'
        with self.assertRaisesRegex(ValueError,'explain exclusion'):
            c.validate(d)


if __name__ == '__main__':
    unittest.main()
