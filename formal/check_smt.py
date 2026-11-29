"""Run reference SMT obligations with the Z3 executable or shared library."""
import ctypes
import ctypes.util
import pathlib
import shutil
import subprocess

path = pathlib.Path(__file__).with_name('coverage_contract.smt2')
if shutil.which('z3'):
    output = subprocess.check_output(['z3', '-smt2', str(path)], text=True)
else:
    name = ctypes.util.find_library('z3')
    if not name:
        raise RuntimeError('Z3 required; no silent skip')
    z3 = ctypes.CDLL(name)
    for name, args, restype in [
        ('Z3_mk_config', [], ctypes.c_void_p),
        ('Z3_mk_context', [ctypes.c_void_p], ctypes.c_void_p),
        ('Z3_del_config', [ctypes.c_void_p], None),
        ('Z3_del_context', [ctypes.c_void_p], None),
        ('Z3_eval_smtlib2_string', [ctypes.c_void_p, ctypes.c_char_p], ctypes.c_char_p),
    ]:
        f = getattr(z3, name)
        f.argtypes, f.restype = args, restype
    cfg = z3.Z3_mk_config()
    ctx = z3.Z3_mk_context(cfg)
    z3.Z3_del_config(cfg)
    try:
        output = z3.Z3_eval_smtlib2_string(ctx, path.read_bytes()).decode()
    finally:
        z3.Z3_del_context(ctx)
expected = ['unsat'] * 4 + ['sat'] * 10 + ['unsat'] * 3 + ['sat'] * 3
actual = output.split()
assert actual == expected, (actual, expected)
print('Z3: 7 invariant queries UNSAT; 10 reachability queries SAT; 3 mutant counterexamples SAT')
