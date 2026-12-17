"""Canonical expected-test-set digest, independent of external inventory digest."""
import hashlib
import itertools
import json
import re
import subprocess
import unittest

DOMAIN = b'atto-bound-test-set-v1\n'


def digest(rows):
    if not 1 <= len(rows) <= 4096:
        raise ValueError('test count')
    items = {}
    for test_id, sha in rows:
        if not isinstance(test_id, str) or not re.fullmatch(r'[A-Za-z0-9_.:/-]{1,512}', test_id):
            raise ValueError('test ID')
        if not isinstance(sha, str) or not re.fullmatch(r'[a-f0-9]{64}', sha) or test_id in items:
            raise ValueError('test digest or duplicate')
        items[test_id] = sha
    return hashlib.sha256(DOMAIN + json.dumps(sorted(items.items()), separators=(',', ':')).encode('ascii')).hexdigest()


class Cases(unittest.TestCase):
    def test_order_and_content(self):
        base = [(x, str(i)*64) for i,x in enumerate(['a','B','a/b','a:b','a-b','a_b'])]
        expected = digest(base)
        for p in itertools.permutations(base):
            self.assertEqual(digest(p), expected)
        for mask in range(1,64):
            changed = [(k, 'f'*64 if mask & (1<<i) else v) for i,(k,v) in enumerate(base)]
            self.assertNotEqual(digest(changed), expected)
        for mask in range(1,63):
            self.assertNotEqual(digest([r for i,r in enumerate(base) if mask & (1<<i)]), expected)
        self.assertEqual(digest([('t','e'*64)]), '801d8809662a7141064ffbdb856659f68a06e9aa598092e50256ddf2456f1b5e')
        for bad in [[], base+[base[0]], [('é','a'*64)], [('bad id','a'*64)], [('x','A'*64)], [('x','a'*63)]]:
            with self.assertRaises(ValueError): digest(bad)

    def test_node_differential(self):
        rows = [[('a','a'*64),('B','b'*64),('a/b','c'*64)], [('t','e'*64)], [('a'*512,'0'*64)]]
        rows += [[(f't{i}', f'{i:064x}') for i in range(1,n+1)] for n in range(1,65)]
        node = r'''const crypto=require('node:crypto');let rows=JSON.parse(require('node:fs').readFileSync(0,'utf8'));for(let r of rows){r.sort((a,b)=>a[0]<b[0]?-1:a[0]>b[0]?1:0);console.log(crypto.createHash('sha256').update('atto-bound-test-set-v1\n'+JSON.stringify(r)).digest('hex'));}'''
        actual = subprocess.run(['node','-e',node],input=json.dumps(rows),text=True,capture_output=True,check=True).stdout.splitlines()
        self.assertEqual(actual,[digest(r) for r in rows])


if __name__ == '__main__': unittest.main()
