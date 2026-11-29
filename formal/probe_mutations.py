"""Negative controls for the executable reference oracle."""
import native_probe_model as model

original = model.render
mutations = {
    'missing_error_probe': ('  call void @cov_hit(i32 3)\n', ''),
    'missing_cleanup': ('  store i32 %next, ptr @closed\n', ''),
    'double_cleanup': ('  %next = add i32 %count, 1', '  %next = add i32 %count, 2'),
    'wrong_error_precedence': ('  %result = select i1 %no_prior, i32 4, i32 %prior', '  %result = select i1 %no_prior, i32 4, i32 4'),
    'wrong_probe_ordinal': ('  call void @cov_hit(i32 5)\n', '  call void @cov_hit(i32 6)\n'),
}

for name, (before, after) in mutations.items():
    assert before in original(True), name
    model.render = lambda enabled, b=before, a=after: original(enabled).replace(b, a)
    try:
        model.check()
    except AssertionError:
        print(f'{name}: detected')
    else:
        raise AssertionError(f'{name}: mutation survived')
    finally:
        model.render = original
print(f'Native reference mutation checks: {len(mutations)}/{len(mutations)} detected')
