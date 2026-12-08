//! Packed single-precision matrix products, `C = A·B` with a fused epilogue. Both operands are
//! packed into panels: `A` into runs of `MR` rows and `B` into runs of `NR` columns, each panel
//! storing its whole depth contiguously, so a microkernel streams two short vectors per step.
//! Weights are packed once at load; activations are packed per call. The microkernel is chosen
//! once per process from the CPU (NEON on aarch64, AVX2+FMA on x86_64, a portable one otherwise).
//! On Apple silicon Macs the kernel runs on the matrix coprocessor instead.

#[cfg(all(target_arch = "aarch64", target_os = "macos"))]
mod amx;
#[cfg(target_arch = "x86_64")]
mod avx2;
#[cfg(target_arch = "aarch64")]
mod neon;
mod scalar;

use crate::pool;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Isa {
    Scalar,
    #[cfg(target_arch = "aarch64")]
    Neon,
    #[cfg(all(target_arch = "aarch64", target_os = "macos"))]
    Amx,
    #[cfg(target_arch = "x86_64")]
    Avx2,
}

pub fn isa() -> Isa {
    static ISA: std::sync::OnceLock<Isa> = std::sync::OnceLock::new();
    *ISA.get_or_init(|| {
        if std::env::var_os("FILEID_NN_SCALAR").is_some() {
            return Isa::Scalar;
        }
        #[cfg(all(target_arch = "aarch64", target_os = "macos"))]
        if std::env::var_os("FILEID_NN_NO_AMX").is_none() {
            return Isa::Amx;
        }
        #[cfg(target_arch = "aarch64")]
        {
            if std::arch::is_aarch64_feature_detected!("neon") {
                return Isa::Neon;
            }
        }
        #[cfg(target_arch = "x86_64")]
        {
            if std::arch::is_x86_feature_detected!("avx2") && std::arch::is_x86_feature_detected!("fma") {
                return Isa::Avx2;
            }
        }
        Isa::Scalar
    })
}

/// The kernel for an A operand of `m` rows: AMX tiles are 32 rows tall, so shorter operands
/// run on the vector unit instead of filling half-empty tiles.
pub fn isa_for_rows(m: usize) -> Isa {
    let isa = isa();
    #[cfg(all(target_arch = "aarch64", target_os = "macos"))]
    if isa == Isa::Amx && m < amx::MR {
        return Isa::Neon;
    }
    let _ = m;
    isa
}

/// Columns per B panel that pair with the packed A operand `a`.
pub fn b_panel_for(a: &Packed) -> usize {
    isa_with(Some(a.panel), None).nr()
}

/// The kernel whose panels have `mr` rows (A) or `nr` columns (B), among those this CPU runs.
fn isa_with(mr: Option<usize>, nr: Option<usize>) -> Isa {
    let fits = |isa: Isa| mr.is_none_or(|mr| mr == isa.mr()) && nr.is_none_or(|nr| nr == isa.nr());
    [isa(), isa_for_rows(0)]
        .into_iter()
        .find(|isa| fits(*isa))
        .expect("operands packed for a kernel this CPU does not run")
}

impl Isa {
    pub fn mr(self) -> usize {
        match self {
            Isa::Scalar => scalar::MR,
            #[cfg(target_arch = "aarch64")]
            Isa::Neon => neon::MR,
            #[cfg(all(target_arch = "aarch64", target_os = "macos"))]
            Isa::Amx => amx::MR,
            #[cfg(target_arch = "x86_64")]
            Isa::Avx2 => avx2::MR,
        }
    }

    pub fn nr(self) -> usize {
        match self {
            Isa::Scalar => scalar::NR,
            #[cfg(target_arch = "aarch64")]
            Isa::Neon => neon::NR,
            #[cfg(all(target_arch = "aarch64", target_os = "macos"))]
            Isa::Amx => amx::NR,
            #[cfg(target_arch = "x86_64")]
            Isa::Avx2 => avx2::NR,
        }
    }

    /// `C[MR×NR] (=|+=) A_panel · B_panel` over depth `k`, with `C` rows `ldc` apart.
    ///
    /// # Safety
    /// `a` holds `k·MR` and `b` `k·NR` readable floats; `c` addresses an `MR×NR` tile with rows
    /// `ldc` apart.
    unsafe fn kernel(self, k: usize, a: *const f32, b: *const f32, c: *mut f32, ldc: usize, first: bool) {
        // SAFETY: forwarded from the caller; the ISA variant exists only once detected.
        unsafe {
            match self {
                Isa::Scalar => scalar::kernel(k, a, b, c, ldc, first),
                #[cfg(target_arch = "aarch64")]
                Isa::Neon => neon::kernel(k, a, b, c, ldc, first),
                #[cfg(all(target_arch = "aarch64", target_os = "macos"))]
                Isa::Amx => amx::kernel(k, a, b, c, ldc, first),
                #[cfg(target_arch = "x86_64")]
                Isa::Avx2 => avx2::kernel(k, a, b, c, ldc, first),
            }
        }
    }
}

/// A matrix packed into panels of `panel` rows (A role) or columns (B role).
#[derive(Debug, Clone)]
pub struct Packed {
    /// Rows of A, or columns of B.
    pub len: usize,
    pub depth: usize,
    pub panel: usize,
    store: Store,
}

#[derive(Debug, Clone)]
enum Store {
    /// Panels from `start`, which sits on an `ALIGN`-byte boundary.
    F32 { data: Vec<f32>, start: usize },
    /// Half-precision weights, widened a cache-sized block at a time as products use them.
    F16(Vec<u16>),
}

impl Packed {
    fn panels(&self) -> usize {
        self.len.div_ceil(self.panel)
    }

    fn panel_ptr(&self, index: usize) -> *const f32 {
        debug_assert!(index < self.panels());
        // SAFETY: `data` holds `panels() · depth · panel` floats.
        match &self.store {
            // SAFETY: as above.
            Store::F32 { data, start } => unsafe { data.as_ptr().add(start + index * self.depth * self.panel) },
            Store::F16(_) => unreachable!("half panels are widened before use"),
        }
    }
}

/// Element `(i, p)` of a strided source matrix: `data[i·rs + p·cs]`.
#[derive(Clone, Copy)]
pub struct Strided<'a, T = f32> {
    pub data: &'a [T],
    pub rs: usize,
    pub cs: usize,
}

/// Packs `len × depth` (element `(i, p)` from `src`) into panels of `panel` along `i`.
pub fn pack(src: Strided<'_>, len: usize, depth: usize, panel: usize) -> Packed {
    let mut packed = Packed::zeroed(len, depth, panel);
    pack_into(src, len, depth, panel, packed.panels_mut());
    packed
}

const ALIGN: usize = 128;

impl Packed {
    pub fn zeroed(len: usize, depth: usize, panel: usize) -> Packed {
        let (data, start) = aligned(len.div_ceil(panel) * depth * panel);
        Packed {
            len,
            depth,
            panel,
            store: Store::F32 { data, start },
        }
    }

    /// The panels, `panels · depth · panel` floats.
    /// Panels laid out in `buffer` (a recycled allocation whose contents do not matter), so a
    /// per-run operand does not fault in fresh pages each time.
    pub fn in_buffer(mut buffer: Vec<f32>, len: usize, depth: usize, panel: usize) -> Packed {
        let size = Self::buffer_len(len, depth, panel);
        if buffer.len() < size {
            buffer.resize(size, 0.0);
        }
        let start = buffer.as_ptr().align_offset(ALIGN).min(ALIGN / 4);
        Packed {
            len,
            depth,
            panel,
            store: Store::F32 { data: buffer, start },
        }
    }

    /// Floats [`Packed::in_buffer`] needs for these panels.
    pub fn buffer_len(len: usize, depth: usize, panel: usize) -> usize {
        len.div_ceil(panel) * depth * panel + ALIGN / 4
    }

    /// The allocation behind f32 panels, for reuse.
    pub fn into_buffer(self) -> Option<Vec<f32>> {
        match self.store {
            Store::F32 { data, .. } => Some(data),
            Store::F16(_) => None,
        }
    }

    pub fn panels_mut(&mut self) -> &mut [f32] {
        let size = self.len.div_ceil(self.panel) * self.depth * self.panel;
        match &mut self.store {
            Store::F32 { data, start } => &mut data[*start..*start + size],
            Store::F16(_) => unreachable!("only f32 panels are filled in place"),
        }
    }

    pub fn bytes(&self) -> usize {
        match &self.store {
            Store::F32 { data, .. } => 4 * data.len(),
            Store::F16(data) => 2 * data.len(),
        }
    }

    fn is_half(&self) -> bool {
        matches!(self.store, Store::F16(_))
    }
}

/// A zeroed buffer of at least `size` floats and the index where an `ALIGN`-byte aligned run of
/// `size` starts.
fn aligned(size: usize) -> (Vec<f32>, usize) {
    let data = vec![0f32; size + ALIGN / 4];
    let start = data.as_ptr().align_offset(ALIGN).min(ALIGN / 4);
    (data, start)
}

/// Packs a `k × n` half-precision weight (element `(p, j)` at `data[p·rs + j·cs]`) for the B role,
/// keeping it in half precision.
pub fn pack_b_half(data: &[u16], k: usize, n: usize, rs: usize, cs: usize) -> Packed {
    let panel = isa().nr();
    let mut store = vec![0u16; n.div_ceil(panel) * k * panel];
    pack_into(Strided { data, rs: cs, cs: rs }, n, k, panel, &mut store);
    Packed {
        len: n,
        depth: k,
        panel,
        store: Store::F16(store),
    }
}

impl Packed {}

/// A full panel of `N` contiguous source columns per depth step, copied with a fixed size so the
/// copies inline instead of calling `memmove` for every few bytes.
fn copy_columns<T: Copy, const N: usize>(src: Strided<'_, T>, i0: usize, depth: usize, chunk: &mut [T]) -> bool {
    let (panels, _) = chunk.as_chunks_mut::<N>();
    for (p, dst) in panels[..depth].iter_mut().enumerate() {
        let start = p * src.cs + i0;
        *dst = src.data[start..start + N].try_into().expect("a full panel of columns");
    }
    true
}

pub fn pack_into<T: Copy + Default + Send + Sync>(
    src: Strided<'_, T>,
    len: usize,
    depth: usize,
    panel: usize,
    out: &mut [T],
) {
    let panels = len.div_ceil(panel);
    debug_assert!(out.len() >= panels * depth * panel);
    if len > 0 && depth > 0 {
        assert!(
            (len - 1) * src.rs + (depth - 1) * src.cs < src.data.len(),
            "pack source out of bounds"
        );
    }
    let per_panel = depth * panel;
    let work = |index: usize, chunk: &mut [T]| {
        let i0 = index * panel;
        let rows = panel.min(len - i0);
        if src.cs == 1 {
            let mut r = 0;
            while r + 4 <= rows {
                let line = |q: usize| &src.data[(i0 + r + q) * src.rs..][..depth];
                let (a, b, c, d) = (line(0), line(1), line(2), line(3));
                for ((((dst, a), b), c), d) in chunk[r..].chunks_mut(panel).zip(a).zip(b).zip(c).zip(d) {
                    dst[..4].copy_from_slice(&[*a, *b, *c, *d]);
                }
                r += 4;
            }
            for r in r..rows {
                let row = &src.data[(i0 + r) * src.rs..(i0 + r) * src.rs + depth];
                for (p, v) in row.iter().enumerate() {
                    chunk[p * panel + r] = *v;
                }
            }
        } else if src.rs == 1 {
            let copied = rows == panel
                && match panel {
                    8 => copy_columns::<T, 8>(src, i0, depth, chunk),
                    12 => copy_columns::<T, 12>(src, i0, depth, chunk),
                    16 => copy_columns::<T, 16>(src, i0, depth, chunk),
                    32 => copy_columns::<T, 32>(src, i0, depth, chunk),
                    _ => false,
                };
            if !copied {
                for p in 0..depth {
                    let col = &src.data[p * src.cs + i0..p * src.cs + i0 + rows];
                    chunk[p * panel..p * panel + rows].copy_from_slice(col);
                }
            }
        } else {
            for p in 0..depth {
                for r in 0..rows {
                    chunk[p * panel + r] = src.data[(i0 + r) * src.rs + p * src.cs];
                }
            }
        }
        for p in 0..depth {
            chunk[p * panel + rows..p * panel + panel].fill(T::default());
        }
    };
    let out = &mut out[..panels * per_panel];
    if panels * per_panel >= 1 << 15 {
        let per_chunk = pool::chunk_len(panels, 1);
        pool::for_each_chunk_mut(out, per_chunk * per_panel, &|chunk_index, chunk| {
            for (j, panel_data) in chunk.chunks_mut(per_panel).enumerate() {
                work(chunk_index * per_chunk + j, panel_data);
            }
        });
    } else {
        for (index, chunk) in out.chunks_mut(per_panel).enumerate() {
            work(index, chunk);
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Bias<'a> {
    None,
    /// One value per row of C.
    Row(&'a [f32]),
    /// One value per column of C.
    Col(&'a [f32]),
}

#[derive(Clone, Copy, Debug)]
pub enum Act<'a> {
    None,
    Relu,
    /// Leaky slope per row of C.
    PreluRow(&'a [f32]),
    /// Leaky slope per column of C.
    PreluCol(&'a [f32]),
}

#[derive(Clone, Copy, Debug)]
pub struct Epilogue<'a> {
    pub bias: Bias<'a>,
    pub act: Act<'a>,
}

impl Epilogue<'_> {
    pub const NONE: Epilogue<'static> = Epilogue {
        bias: Bias::None,
        act: Act::None,
    };

    fn apply(&self, c: &mut [f32], ldc: usize, row0: usize, rows: usize, col0: usize, cols: usize) {
        if matches!(self.bias, Bias::None) && matches!(self.act, Act::None) {
            return;
        }
        for r in 0..rows {
            let line = &mut c[r * ldc..r * ldc + cols];
            match self.bias {
                Bias::None => {}
                Bias::Row(b) => {
                    let b = b[row0 + r];
                    line.iter_mut().for_each(|v| *v += b);
                }
                Bias::Col(b) => line.iter_mut().zip(&b[col0..col0 + cols]).for_each(|(v, b)| *v += b),
            }
            match self.act {
                Act::None => {}
                Act::Relu => line.iter_mut().for_each(|v| *v = v.max(0.0)),
                Act::PreluRow(s) => {
                    let s = s[row0 + r];
                    line.iter_mut().for_each(|v| *v = if *v < 0.0 { *v * s } else { *v });
                }
                Act::PreluCol(s) => line
                    .iter_mut()
                    .zip(&s[col0..col0 + cols])
                    .for_each(|(v, s)| *v = if *v < 0.0 { *v * s } else { *v }),
            }
        }
    }
}

const KC: usize = 512;
/// Column panels finished before the epilogue runs over them, so it sweeps long rows still in cache.
const EPILOGUE_PANELS: usize = 16;

struct OutPtr(*mut f32);
// SAFETY: tasks write disjoint tiles of the output.
unsafe impl Sync for OutPtr {}

impl OutPtr {
    fn get(&self) -> *mut f32 {
        self.0
    }
}

/// `C (m×n, rows ldc apart) = A·B`, then the epilogue. `a` is packed in `MR` panels and `b` in
/// `NR` panels of the current ISA, both of depth `k`.
pub fn gemm(a: &Packed, b: &Packed, c: &mut [f32], ldc: usize, epilogue: &Epilogue<'_>) {
    let isa = isa_with(Some(a.panel), Some(b.panel));
    let (m, n, k) = (a.len, b.len, a.depth);
    assert_eq!(b.depth, k, "operand depths differ");
    assert!(!a.is_half(), "the A operand is never half precision");
    if m == 0 || n == 0 {
        return;
    }
    assert!(ldc >= n && c.len() >= (m - 1) * ldc + n, "output too small");
    if k == 0 {
        for r in 0..m {
            c[r * ldc..r * ldc + n].fill(0.0);
        }
        epilogue.apply(c, ldc, 0, m, 0, n);
        return;
    }
    let (mr, nr) = (isa.mr(), isa.nr());
    let (pm, pn) = (a.panels(), b.panels());
    let threads = pool::width();
    let flops = m * n * k;
    // Half-precision B panels are widened once per task, so tasks over half weights take more rows
    // each to spread that cost over more products.
    let block_rows = if b.is_half() { 1024 } else { 128 };
    let m_block = pm.min((block_rows / mr).max(1));
    let tm = pm.div_ceil(m_block);
    let wanted = if flops < 1 << 16 { 1 } else { threads * 3 };
    let tn = wanted.div_ceil(tm).clamp(1, pn);
    let n_block = pn.div_ceil(tn);
    let tn = pn.div_ceil(n_block);
    let out = OutPtr(c.as_mut_ptr());
    let c_len = c.len();
    let task = |index: usize| {
        let (bm, bn) = (index / tn, index % tn);
        let (pm0, pm1) = (bm * m_block, ((bm + 1) * m_block).min(pm));
        let (pn0, pn1) = (bn * n_block, ((bn + 1) * n_block).min(pn));
        let mut edge = [0f32; 32 * 32];
        let mut wide = match &b.store {
            Store::F16(_) => aligned(KC.min(k) * nr),
            Store::F32 { .. } => (Vec::new(), 0),
        };
        let mut k0 = 0;
        while k0 < k {
            let kc = KC.min(k - k0);
            let first = k0 == 0;
            for g0 in (pn0..pn1).step_by(EPILOGUE_PANELS) {
                let g1 = (g0 + EPILOGUE_PANELS).min(pn1);
                for jp in g0..g1 {
                    let j0 = jp * nr;
                    let cols = nr.min(n - j0);
                    let bp = match &b.store {
                        // SAFETY: panel `jp` exists and holds `k · nr` floats; `k0 + kc <= k`.
                        Store::F32 { .. } => unsafe { b.panel_ptr(jp).add(k0 * nr) },
                        Store::F16(half) => {
                            let from = (jp * k + k0) * nr;
                            let (buf, start) = &mut wide;
                            let dst = &mut buf[*start..*start + kc * nr];
                            crate::tensor::widen_f16(&half[from..from + kc * nr], dst);
                            dst.as_ptr()
                        }
                    };
                    for ip in pm0..pm1 {
                        let i0 = ip * mr;
                        let rows = mr.min(m - i0);
                        // SAFETY: as for `bp`, with `mr`.
                        let ap = unsafe { a.panel_ptr(ip).add(k0 * mr) };
                        if rows == mr && cols == nr {
                            // SAFETY: the tile `i0..i0+mr × j0..j0+nr` lies inside `c` (checked
                            // above) and no other task writes it.
                            unsafe { isa.kernel(kc, ap, bp, out.get().add(i0 * ldc + j0), ldc, first) };
                        } else {
                            // SAFETY: row `r < rows` of this task's tile, `cols` floats inside `c`.
                            let line = |r: usize| unsafe {
                                std::slice::from_raw_parts_mut(out.get().add((i0 + r) * ldc + j0), cols)
                            };
                            if !first {
                                for r in 0..rows {
                                    edge[r * nr..r * nr + cols].copy_from_slice(line(r));
                                }
                            }
                            // SAFETY: `edge` holds `mr × nr` floats with rows `nr` apart.
                            unsafe { isa.kernel(kc, ap, bp, edge.as_mut_ptr(), nr, first) };
                            for r in 0..rows {
                                line(r).copy_from_slice(&edge[r * nr..r * nr + cols]);
                            }
                        }
                    }
                }
                if k0 + kc == k {
                    let (i0, j0) = (pm0 * mr, g0 * nr);
                    let (rows, cols) = ((pm1 * mr).min(m) - i0, (g1 * nr).min(n) - j0);
                    let start = i0 * ldc + j0;
                    let span = (rows - 1) * ldc + cols;
                    debug_assert!(start + span <= c_len);
                    // SAFETY: the block is this task's alone and lies inside `c`.
                    let block = unsafe { std::slice::from_raw_parts_mut(out.get().add(start), span) };
                    epilogue.apply(block, ldc, i0, rows, j0, cols);
                }
            }
            k0 += kc;
        }
    };
    pool::run(tm * tn, &task);
}

/// `C (m×n) = A (m×k, strided) · B`, packing `A` on the way.
pub fn gemm_a(a: Strided<'_>, m: usize, b: &Packed, c: &mut [f32], ldc: usize, epilogue: &Epilogue<'_>) {
    let mr = isa_with(None, Some(b.panel)).mr();
    with_scratch(&SCRATCH_A, a, m, b.depth, mr, |packed| {
        gemm(packed, b, c, ldc, epilogue)
    });
}

thread_local! {
    /// Per-call packed operands, kept so each product does not allocate (and fault in) new panels.
    static SCRATCH_A: std::cell::Cell<Vec<f32>> = const { std::cell::Cell::new(Vec::new()) };
    static SCRATCH_B: std::cell::Cell<Vec<f32>> = const { std::cell::Cell::new(Vec::new()) };
}

/// Packs `src` into this thread's `slot` buffer for the duration of `f`.
fn with_scratch<R>(
    slot: &'static std::thread::LocalKey<std::cell::Cell<Vec<f32>>>,
    src: Strided<'_>,
    len: usize,
    depth: usize,
    panel: usize,
    f: impl FnOnce(&Packed) -> R,
) -> R {
    let mut packed = Packed::in_buffer(slot.take(), len, depth, panel);
    pack_into(src, len, depth, panel, packed.panels_mut());
    let result = f(&packed);
    if let Some(buffer) = packed.into_buffer() {
        slot.set(buffer);
    }
    result
}

/// `C = A · B` with both operands strided (`A[i][p] = a[i·rs + p·cs]`, `B[p][j] = b[p·rs + j·cs]`),
/// packing both.
pub fn gemm_ab(a: Strided<'_>, b: Strided<'_>, m: usize, n: usize, k: usize, c: &mut [f32], ldc: usize) {
    let isa = isa_for_rows(m);
    let bt = Strided {
        data: b.data,
        rs: b.cs,
        cs: b.rs,
    };
    with_scratch(&SCRATCH_A, a, m, k, isa.mr(), |pa| {
        with_scratch(&SCRATCH_B, bt, n, k, isa.nr(), |pb| {
            gemm(pa, pb, c, ldc, &Epilogue::NONE)
        })
    });
}

/// Packs a `k × n` weight (element `(p, j)` at `data[p·rs + j·cs]`) for the B role.
pub fn pack_b(data: &[f32], k: usize, n: usize, rs: usize, cs: usize) -> Packed {
    pack(Strided { data, rs: cs, cs: rs }, n, k, isa().nr())
}

/// Packs an `m × k` weight for the A role.
pub fn pack_a(data: &[f32], m: usize, k: usize, rs: usize, cs: usize) -> Packed {
    pack(Strided { data, rs, cs }, m, k, isa_for_rows(m).mr())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reference(a: &[f32], b: &[f32], m: usize, n: usize, k: usize) -> Vec<f32> {
        let mut c = vec![0f32; m * n];
        for i in 0..m {
            for j in 0..n {
                let mut s = 0f64;
                for p in 0..k {
                    s += f64::from(a[i * k + p]) * f64::from(b[p * n + j]);
                }
                c[i * n + j] = s as f32;
            }
        }
        c
    }

    fn values(len: usize, seed: u32) -> Vec<f32> {
        let mut state = seed.wrapping_mul(2_654_435_761).wrapping_add(1);
        (0..len)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                (state % 2001) as f32 / 1000.0 - 1.0
            })
            .collect()
    }

    #[test]
    fn products_match_a_reference_for_ragged_shapes() {
        for &(m, n, k) in &[
            (1, 1, 1),
            (3, 5, 7),
            (8, 12, 16),
            (13, 29, 600),
            (50, 100, 1030),
            (1, 777, 64),
            (97, 3, 5),
        ] {
            let a = values(m * k, 1);
            let b = values(k * n, 2);
            let want = reference(&a, &b, m, n, k);
            let packed = pack_b(&b, k, n, n, 1);
            let mut c = vec![f32::NAN; m * n];
            gemm_a(
                Strided { data: &a, rs: k, cs: 1 },
                m,
                &packed,
                &mut c,
                n,
                &Epilogue::NONE,
            );
            for (got, want) in c.iter().zip(&want) {
                assert!(
                    (got - want).abs() < 1e-4 * (k as f32).sqrt(),
                    "{m}x{n}x{k}: {got} vs {want}"
                );
            }
            let mut c2 = vec![f32::NAN; m * n];
            gemm_ab(
                Strided { data: &a, rs: k, cs: 1 },
                Strided { data: &b, rs: n, cs: 1 },
                m,
                n,
                k,
                &mut c2,
                n,
            );
            assert_eq!(c, c2);
        }
    }

    #[test]
    fn epilogues_add_bias_and_activate() {
        let (m, n, k) = (9, 14, 3);
        let a = values(m * k, 3);
        let b = values(k * n, 4);
        let bias: Vec<f32> = (0..n).map(|j| j as f32 * 0.1).collect();
        let slope: Vec<f32> = (0..m).map(|i| i as f32 * 0.01).collect();
        let want = reference(&a, &b, m, n, k);
        let mut c = vec![0f32; m * n];
        let packed = pack_b(&b, k, n, n, 1);
        let epilogue = Epilogue {
            bias: Bias::Col(&bias),
            act: Act::PreluRow(&slope),
        };
        gemm_a(Strided { data: &a, rs: k, cs: 1 }, m, &packed, &mut c, n, &epilogue);
        for i in 0..m {
            for j in 0..n {
                let v = want[i * n + j] + bias[j];
                let v = if v < 0.0 { v * slope[i] } else { v };
                assert!((c[i * n + j] - v).abs() < 1e-5);
            }
        }
    }
}
