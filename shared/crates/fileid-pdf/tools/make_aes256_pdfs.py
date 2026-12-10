# Writes the AES-256 test files in tests/encrypted (security handler revisions 5 and 6) with an
# encryption side independent of the crate: hashlib for SHA-2 and the openssl CLI for AES.
# Usage: python3 tools/make_aes256_pdfs.py <output dir>
import hashlib, os, subprocess, sys

def aes(mode, key, iv, data, pad=False):
    cmd = ['openssl', 'enc', f'-aes-{len(key)*8}-{mode}', '-K', key.hex(), '-nosalt']
    if iv is not None: cmd += ['-iv', iv.hex()]
    if not pad: cmd += ['-nopad']
    return subprocess.run(cmd, input=data, capture_output=True, check=True).stdout

def hash_2b(pw, salt, udata, r):
    k = hashlib.sha256(pw + salt + udata).digest()
    if r == 5: return k
    i = 0
    while True:
        k1 = (pw + k + udata) * 64
        e = aes('cbc', k[:16], k[16:32], k1)
        k = [hashlib.sha256, hashlib.sha384, hashlib.sha512][sum(e[:16]) % 3](e).digest()
        i += 1
        if i >= 64 and e[-1] <= i - 32: break
    return k[:32]

def build(r, owner, user, out):
    rnd = os.urandom
    fk = rnd(32)
    vs, ks, ovs, oks = rnd(8), rnd(8), rnd(8), rnd(8)
    U = hash_2b(user, vs, b'', r) + vs + ks
    UE = aes('cbc', hash_2b(user, ks, b'', r), bytes(16), fk)
    O = hash_2b(owner, ovs, U, r) + ovs + oks
    OE = aes('cbc', hash_2b(owner, oks, U, r), bytes(16), fk)
    perms = aes('ecb', fk, None, (-4 & 0xffffffff).to_bytes(4, 'little') + b'\xff\xff\xff\xffTadb' + rnd(4))
    def enc(data):
        iv = rnd(16)
        return iv + aes('cbc', fk, iv, data, pad=True)
    content = b'BT /F1 18 Tf 40 100 Td (AES-256 revision %d text) Tj ET' % r
    title = enc(b'Revision %d title' % r)
    body = enc(content)
    objs = [
        b'<< /Type /Catalog /Pages 2 0 R >>',
        b'<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
        b'<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>',
        b'<< /Length %d >>\nstream\n' % len(body) + body + b'\nendstream',
        b'<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>',
        b'<< /Title <' + title.hex().encode() + b'> >>',
        b'<< /Filter /Standard /V 5 /R %d /Length 256 /CF << /StdCF << /CFM /AESV3 /AuthEvent /DocOpen /Length 32 >> >> /StmF /StdCF /StrF /StdCF /P -4 ' % r
        + b'/O <' + O.hex().encode() + b'> /U <' + U.hex().encode() + b'> /OE <' + OE.hex().encode() + b'> /UE <' + UE.hex().encode() + b'> /Perms <' + perms.hex().encode() + b'> >>',
    ]
    pdf = b'%PDF-1.7\n'
    offsets = []
    for i, o in enumerate(objs):
        offsets.append(len(pdf))
        pdf += b'%d 0 obj\n' % (i + 1) + o + b'\nendobj\n'
    x = len(pdf)
    pdf += b'xref\n0 %d\n0000000000 65535 f \n' % (len(objs) + 1)
    for off in offsets: pdf += b'%010d 00000 n \n' % off
    fid = rnd(16).hex().encode()
    pdf += b'trailer\n<< /Size %d /Root 1 0 R /Info 6 0 R /Encrypt 7 0 R /ID [<%s> <%s>] >>\nstartxref\n%d\n%%%%EOF\n' % (len(objs) + 1, fid, fid, x)
    open(out, 'wb').write(pdf)

out = sys.argv[1]
build(6, b'owner', b'', os.path.join(out, 'aes256_r6.pdf'))
build(5, b'owner', b'', os.path.join(out, 'aes256_r5.pdf'))
build(6, b'owner', b'secret', os.path.join(out, 'aes256_r6_user_password.pdf'))
build(6, b'', b'secret', os.path.join(out, 'aes256_r6_empty_owner.pdf'))
