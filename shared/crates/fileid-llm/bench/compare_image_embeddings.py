import sys, numpy as np
a = np.fromfile(sys.argv[1], dtype='<f4'); b = np.fromfile(sys.argv[2], dtype='<f4')
W = int(sys.argv[3]) if len(sys.argv) > 3 else 8192
assert a.size == b.size, (a.size, b.size)
a = a.reshape(-1, W); b = b.reshape(-1, W)
print("tokens", a.shape[0], "width", W)
names = ["main", "deepstack0", "deepstack1", "deepstack2"]
for i in range(W // 2048):
    x = a[:, i*2048:(i+1)*2048].astype(np.float64); y = b[:, i*2048:(i+1)*2048].astype(np.float64)
    d = x - y
    rel = np.linalg.norm(d) / np.linalg.norm(y)
    cos = (x*y).sum(1) / (np.linalg.norm(x, axis=1)*np.linalg.norm(y, axis=1))
    print(f"{names[i]:11s} rel_rms={rel:.5f} max_abs={np.abs(d).max():.4f} ref_max_abs={np.abs(y).max():.3f} ref_rms={np.sqrt((y**2).mean()):.4f} cos_min={cos.min():.6f} cos_mean={cos.mean():.6f}")
