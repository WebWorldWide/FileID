import sys, os, subprocess, statistics, json
from concurrent.futures import ThreadPoolExecutor
G = os.path.expanduser(os.environ['PDFGATE'])
CER = os.path.expanduser(os.environ.get('PDFGATE_CER', os.environ['PDFGATE']))
PK = os.path.expanduser(os.environ['PDFKIT_TEXT'])
WORK = os.path.expanduser(os.environ['COMPARE_WORK'])
name, listfile = sys.argv[1], sys.argv[2]
reference = sys.argv[3] if len(sys.argv) > 3 else 'pdftotext'
work = f'{WORK}/{name}'
os.makedirs(work + '/pk', exist_ok=True)
os.makedirs(work + '/pf', exist_ok=True)
files = [l for l in open(listfile).read().split('\n') if l]
open(work + '/files.txt', 'w').write('\n'.join(files) + '\n')
r = subprocess.run([PK, work + '/files.txt', work + '/pk'], capture_output=True, text=True)
print('pdfkit:', r.stdout.strip())
PF_PYTHON = os.path.expanduser(os.environ['PDFIUM_PYTHON'])
r = subprocess.run([PF_PYTHON, os.path.join(os.path.dirname(os.path.abspath(__file__)), 'pdfium_text.py'), work + '/files.txt', work + '/pf'], capture_output=True, text=True)
print('pdfium:', r.stdout.strip(), r.stderr.strip()[-200:])
def cer(a, b):
    o = subprocess.run([CER, '--cer', a, b], capture_output=True, text=True).stdout.split()
    return float(o[0]), float(o[1])
def one(i):
    f = files[i]
    d = f'{work}/t{i}'
    os.makedirs(d, exist_ok=True)
    ours = subprocess.run([G, '--text', f], capture_output=True, text=True)
    open(d + '/ours.txt', 'w').write(ours.stdout)
    ok = ours.returncode == 0 and ours.stdout.strip() != '' or not ours.stderr.strip()
    pt = subprocess.run(['pdftotext', '-enc', 'UTF-8', '-q', f, '-'], capture_output=True, text=True).stdout
    open(d + '/pt.txt', 'w').write(pt)
    pkf = f'{work}/pk/{i}.txt'
    pkt, pkn = '', None
    if os.path.exists(pkf):
        raw = open(pkf, errors='replace').read()
        if not raw.startswith('FAIL'):
            head, _, pkt = raw.partition('\n')
            pkn = int(head.rsplit('\t', 1)[1])
    open(d + '/pk.txt', 'w').write(pkt)
    pff = f'{work}/pf/{i}.txt'
    pft, pfn = '', None
    if os.path.exists(pff):
        raw = open(pff, errors='replace').read()
        if not raw.startswith('FAIL'):
            head, _, pft = raw.partition('\n')
            pfn = int(head.rsplit('\t', 1)[1])
    open(d + '/pf.txt', 'w').write(pft)
    truth = os.path.splitext(f)[0] + '.txt'
    res = {'file': f, 'err': ours.stderr.strip(), 'pk_pages': pkn}
    ref = truth if reference == 'truth' and os.path.exists(truth) else d + '/pt.txt'
    res['ref'] = 'truth' if ref == truth else 'pdftotext'
    res['ours'] = cer(ref, d + '/ours.txt')
    if pkn is not None: res['pk'] = cer(ref, d + '/pk.txt')
    if pfn is not None: res['pf'] = cer(ref, d + '/pf.txt')
    res['pt'] = cer(ref, d + '/pt.txt') if ref == truth else None
    return res
with ThreadPoolExecutor(4) as ex:
    out = list(ex.map(one, range(len(files))))
json.dump(out, open(work + '/result.json', 'w'))
def summ(vals):
    vals = sorted(vals)
    if not vals: return 'n/a'
    p = lambda q: vals[min(len(vals)-1, int(q*len(vals)))]
    return f'median {statistics.median(vals)*100:.2f}% p95 {p(0.95)*100:.2f}% worst {vals[-1]*100:.2f}% n={len(vals)}'
for key in ('ours', 'pk', 'pf', 'pt'):
    for idx, label in ((0, 'whitespace collapsed'), (1, 'whitespace ignored')):
        v = [r[key][idx] for r in out if r.get(key)]
        print(f'{name} {key} vs reference ({label}): {summ(v)}')
print(name, 'reference kinds:', {k: sum(1 for r in out if r['ref']==k) for k in ('truth','pdftotext')})
