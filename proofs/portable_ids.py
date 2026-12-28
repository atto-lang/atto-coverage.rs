"""Bounded host reference for CLI/coverage portable IDs, not Rust execution."""
import itertools
import re


def cli(value):
    return re.fullmatch(r'[A-Za-z0-9_.:/-]{1,512}', value) is not None


def coverage(value):
    data = value.encode('utf-8', errors='surrogatepass')
    return 1 <= len(data) <= 512 and all(
        65 <= b <= 90 or 97 <= b <= 122 or 48 <= b <= 57 or b in b'_.:/-'
        for b in data)


def check(value):
    if cli(value) != coverage(value):
        raise RuntimeError(repr(value))


cases = 0
for cp in range(0x110000):
    check(chr(cp))
    cases += 1
alphabet = ('a', 'Z', '0', '_', '.', ':', '/', '-', ' ', '\\', '\n', 'é', '🙂', '\u200b')
for n in range(4):
    for parts in itertools.product(alphabet, repeat=n):
        check(''.join(parts))
        cases += 1
for n in (0, 1, 510, 511, 512, 513, 1024):
    for a in alphabet:
        check(a * n)
        cases += 1
print(f'{cases} portable-ID reference cases passed')
