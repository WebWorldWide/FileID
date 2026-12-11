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

    /// `C[MR×NR] (=|+=) A_panel · B` over depth `k`, with `B` rows `ldb` apart and `C` rows `ldc`
    /// apart.
    ///
    /// # Safety
    /// `a` holds `k·MR` readable floats and `b` `k` rows of `NR`, `ldb` apart (`ldb == NR`, from
    /// a 128-byte aligned panel, for AMX); `c` addresses an `MR×NR` tile with rows `ldc` apart.
    #[allow(clippy::too_many_arguments)]
    unsafe fn kernel(self, k: usize, a: *const f32, b: *const f32, ldb: usize, c: *mut f32, ldc: usize, first: bool) {
        // SAFETY: forwarded from the caller; the ISA variant exists only once detected.
        unsafe {
            match self {
                Isa::Scalar => scalar::kernel(k, a, b, ldb, c, ldc, first),
                #[cfg(target_arch = "aarch64")]
                Isa::Neon => neon::kernel(k, a, b, ldb, c, ldc, first),
                #[cfg(all(target_arch = "aarch64", target_os = "macos"))]
                Isa::Amx => {
                    debug_assert_eq!(ldb, amx::NR);
                    amx::kernel(k, a, b, c, ldc, first)
                }
                #[cfg(target_arch = "x86_64")]
                Isa::Avx2 => avx2::kernel(k, a, b, ldb, c, ldc, first),
            }
        }
    }

    /// Whether the kernel reads `B` rows in place at any stride, so `B` need not be packed.
    fn reads_rows(self) -> bool {
        match self {
            #[cfg(all(target_arch = "aarch64", target_os = "macos"))]
            Isa::Amx => false,
            _ => true,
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

/// Stored elements a streamed pack reads at a time.
const STREAM_BLOCK: usize = 1 << 18;

/// Whether [`pack_b_streamed`] can read a `k × n` weight with these strides in stored order.
pub fn streams(k: usize, n: usize, rs: usize, cs: usize) -> bool {
    (cs == 1 && rs == n) || (rs == 1 && cs == k)
}

/// [`pack_b`] reading the weight in blocks of whole stored rows: `read(start, block)` fills
/// `block` with stored elements `start..start + block.len()`, so the whole weight is never held
/// next to its panels. `block` is the caller's reusable read buffer. Needs [`streams`].
pub fn pack_b_streamed<E>(
    k: usize,
    n: usize,
    rs: usize,
    cs: usize,
    block: &mut Vec<f32>,
    read: impl FnMut(usize, &mut [f32]) -> Result<(), E>,
) -> Result<Packed, E> {
    let panel = isa().nr();
    let (mut data, start) = aligned(n.div_ceil(panel) * k * panel);
    fill_b_streamed(&mut data[start..], k, n, rs, cs, panel, block, read)?;
    Ok(Packed {
        len: n,
        depth: k,
        panel,
        store: Store::F32 { data, start },
    })
}

/// [`pack_b_streamed`] for a half-precision weight, packed as [`pack_b_half`] packs it.
pub fn pack_b_half_streamed<E>(
    k: usize,
    n: usize,
    rs: usize,
    cs: usize,
    block: &mut Vec<u16>,
    read: impl FnMut(usize, &mut [u16]) -> Result<(), E>,
) -> Result<Packed, E> {
    let panel = isa().nr();
    let mut store = vec![0u16; n.div_ceil(panel) * k * panel];
    fill_b_streamed(&mut store, k, n, rs, cs, panel, block, read)?;
    Ok(Packed {
        len: n,
        depth: k,
        panel,
        store: Store::F16(store),
    })
}

#[allow(clippy::too_many_arguments)]
fn fill_b_streamed<T: Copy + Default + Send + Sync, E>(
    out: &mut [T],
    k: usize,
    n: usize,
    rs: usize,
    cs: usize,
    panel: usize,
    block: &mut Vec<T>,
    mut read: impl FnMut(usize, &mut [T]) -> Result<(), E>,
) -> Result<(), E> {
    assert!(
        streams(k, n, rs, cs),
        "a weight streamed in an order it is not stored in"
    );
    let per_panel = k * panel;
    let out = &mut out[..n.div_ceil(panel) * per_panel];
    block.reserve(STREAM_BLOCK.saturating_sub(block.len()));
    if cs == 1 {
        let rows = (STREAM_BLOCK / n.max(1)).clamp(1, k.max(1));
        let mut p0 = 0;
        while p0 < k {
            let p1 = (p0 + rows).min(k);
            block.resize((p1 - p0) * n, T::default());
            read(p0 * n, block)?;
            let src = Strided {
                data: block,
                rs: 1,
                cs: n,
            };
            let per_chunk = pool::chunk_len(n.div_ceil(panel), 1);
            pool::for_each_chunk_mut(out, per_chunk * per_panel, &|chunk_index, chunk| {
                for (j, panel_data) in chunk.chunks_mut(per_panel).enumerate() {
                    let slab = &mut panel_data[p0 * panel..p1 * panel];
                    pack_panel(src, n, p1 - p0, panel, chunk_index * per_chunk + j, slab);
                }
            });
            p0 = p1;
        }
    } else {
        let rows = (STREAM_BLOCK / k.max(1) / panel).max(1) * panel;
        let mut j0 = 0;
        while j0 < n {
            let j1 = (j0 + rows).min(n);
            block.resize((j1 - j0) * k, T::default());
            read(j0 * k, block)?;
            let src = Strided {
                data: block,
                rs: k,
                cs: 1,
            };
            pack_into(src, j1 - j0, k, panel, &mut out[j0 / panel * per_panel..]);
            j0 = j1;
        }
    }
    Ok(())
}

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
    let per_panel = depth * panel;
    if panels * per_panel < 1 << 15 {
        return pack_serial(src, len, depth, panel, out);
    }
    check_pack(&src, len, depth, panel, out.len());
    let out = &mut out[..panels * per_panel];
    let per_chunk = pool::chunk_len(panels, 1);
    pool::for_each_chunk_mut(out, per_chunk * per_panel, &|chunk_index, chunk| {
        for (j, panel_data) in chunk.chunks_mut(per_panel).enumerate() {
            pack_panel(src, len, depth, panel, chunk_index * per_chunk + j, panel_data);
        }
    });
}

/// [`pack_into`] on the calling thread.
fn pack_serial<T: Copy + Default>(src: Strided<'_, T>, len: usize, depth: usize, panel: usize, out: &mut [T]) {
    check_pack(&src, len, depth, panel, out.len());
    let per_panel = depth * panel;
    let panels = len.div_ceil(panel);
    for (index, chunk) in out[..panels * per_panel].chunks_mut(per_panel).enumerate() {
        pack_panel(src, len, depth, panel, index, chunk);
    }
}

fn check_pack<T>(src: &Strided<'_, T>, len: usize, depth: usize, panel: usize, out: usize) {
    debug_assert!(out >= len.div_ceil(panel) * depth * panel);
    if len > 0 && depth > 0 {
        assert!(
            (len - 1) * src.rs + (depth - 1) * src.cs < src.data.len(),
            "pack source out of bounds"
        );
    }
}

/// Panel `index` of [`pack_into`]'s output.
fn pack_panel<T: Copy + Default>(
    src: Strided<'_, T>,
    len: usize,
    depth: usize,
    panel: usize,
    index: usize,
    chunk: &mut [T],
) {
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
    /// Adds the product to what `C` already holds, before the bias.
    pub accumulate: bool,
    pub bias: Bias<'a>,
    pub act: Act<'a>,
}

impl Epilogue<'_> {
    pub const NONE: Epilogue<'static> = Epilogue {
        accumulate: false,
        bias: Bias::None,
        act: Act::None,
    };

    fn apply(&self, c: &mut [f32], ldc: usize, row0: usize, rows: usize, col0: usize, cols: usize) {
        fn each(line: &mut [f32], bias: impl Fn(usize) -> f32, act: impl Fn(f32, usize) -> f32) {
            line.iter_mut().enumerate().for_each(|(j, v)| *v = act(*v + bias(j), j));
        }
        fn with_act(line: &mut [f32], bias: impl Fn(usize) -> f32, act: &Act<'_>, row: usize, col0: usize) {
            let leaky = |v: f32, s: f32| if v < 0.0 { v * s } else { v };
            match *act {
                Act::None => each(line, bias, |v, _| v),
                Act::Relu => each(line, bias, |v, _| v.max(0.0)),
                Act::PreluRow(s) => {
                    let s = s[row];
                    each(line, bias, |v, _| leaky(v, s));
                }
                Act::PreluCol(s) => {
                    let s = &s[col0..col0 + line.len()];
                    each(line, bias, |v, j| leaky(v, s[j]));
                }
            }
        }
        if matches!(self.bias, Bias::None) && matches!(self.act, Act::None) {
            return;
        }
        for r in 0..rows {
            let line = &mut c[r * ldc..r * ldc + cols];
            match self.bias {
                Bias::None => with_act(line, |_| 0.0, &self.act, row0 + r, col0),
                Bias::Row(b) => {
                    let b = b[row0 + r];
                    with_act(line, |_| b, &self.act, row0 + r, col0);
                }
                Bias::Col(b) => {
                    let b = &b[col0..col0 + cols];
                    with_act(line, |j| b[j], &self.act, row0 + r, col0);
                }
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
        if !epilogue.accumulate {
            for r in 0..m {
                c[r * ldc..r * ldc + n].fill(0.0);
            }
        }
        epilogue.apply(c, ldc, 0, m, 0, n);
        return;
    }
    let (mr, pm, pn) = (isa.mr(), a.panels(), b.panels());
    let threads = pool::width();
    let flops = m * n * k;
    let m_block = pm.min(row_block(b, mr));
    let tm = pm.div_ceil(m_block);
    let wanted = if flops < 1 << 16 { 1 } else { threads * 3 };
    let tn = wanted.div_ceil(tm).clamp(1, pn);
    let n_block = pn.div_ceil(tn);
    let tn = pn.div_ceil(n_block);
    let out = OutPtr(c.as_mut_ptr());
    let c_len = c.len();
    let task = |index: usize| {
        let (bm, bn) = (index / tn, index % tn);
        let view = Block {
            isa,
            a,
            rows: bm * m_block..((bm + 1) * m_block).min(pm),
            panels: bn * n_block..((bn + 1) * n_block).min(pn),
            n,
            col0: 0,
            out: &out,
            c_len,
            ldc,
        };
        view.run(&BSource::Packed(b), epilogue);
    };
    pool::run(tm * tn, &task);
}

/// Where a block's `B` columns come from.
enum BSource<'a> {
    Packed(&'a Packed),
    /// `B` read in place: `k` rows, `ld` apart, starting at the block's first column.
    Rows {
        data: &'a [f32],
        ld: usize,
    },
}

/// One task's tiles of `C`: A panels `rows` times B panels `panels`, panel `0` sitting at column
/// `col0` of `C`, which has `n` columns past `col0`.
struct Block<'a> {
    isa: Isa,
    a: &'a Packed,
    rows: std::ops::Range<usize>,
    panels: std::ops::Range<usize>,
    n: usize,
    col0: usize,
    out: &'a OutPtr,
    c_len: usize,
    ldc: usize,
}

impl Block<'_> {
    fn run(&self, b: &BSource<'_>, epilogue: &Epilogue<'_>) {
        let Block {
            isa, a, ldc, n, col0, ..
        } = *self;
        let (mr, nr, m, k) = (isa.mr(), isa.nr(), a.len, a.depth);
        let (pm0, pm1) = (self.rows.start, self.rows.end);
        let (pn0, pn1) = (self.panels.start, self.panels.end);
        let base = self.out.get();
        let mut edge = [0f32; 32 * 32];
        let mut wide = match b {
            BSource::Packed(Packed {
                store: Store::F16(_), ..
            }) => aligned(KC.min(k) * nr),
            _ => (Vec::new(), 0),
        };
        let mut edge_b = Vec::new();
        let mut k0 = 0;
        while k0 < k {
            let kc = KC.min(k - k0);
            let first = k0 == 0 && !epilogue.accumulate;
            for g0 in (pn0..pn1).step_by(EPILOGUE_PANELS) {
                let g1 = (g0 + EPILOGUE_PANELS).min(pn1);
                for jp in g0..g1 {
                    let j0 = jp * nr;
                    let cols = nr.min(n - j0);
                    let (bp, ldb) = match b {
                        BSource::Packed(packed) => match &packed.store {
                            // SAFETY: panel `jp` exists and holds `k · nr` floats; `k0 + kc <= k`.
                            Store::F32 { .. } => (unsafe { packed.panel_ptr(jp).add(k0 * nr) }, nr),
                            Store::F16(half) => {
                                let from = (jp * k + k0) * nr;
                                let (buf, start) = &mut wide;
                                let dst = &mut buf[*start..*start + kc * nr];
                                crate::tensor::widen_f16(&half[from..from + kc * nr], dst);
                                (dst.as_ptr(), nr)
                            }
                        },
                        BSource::Rows { data, ld } if cols == nr => {
                            let start = k0 * ld + j0;
                            assert!(start + (kc - 1) * ld + nr <= data.len(), "B rows out of bounds");
                            (data[start..].as_ptr(), *ld)
                        }
                        BSource::Rows { data, ld } => {
                            edge_b.clear();
                            edge_b.resize(kc * nr, 0.0);
                            for (p, dst) in edge_b.chunks_exact_mut(nr).enumerate() {
                                let start = (k0 + p) * ld + j0;
                                dst[..cols].copy_from_slice(&data[start..start + cols]);
                            }
                            (edge_b.as_ptr(), nr)
                        }
                    };
                    for ip in pm0..pm1 {
                        let i0 = ip * mr;
                        let rows = mr.min(m - i0);
                        // SAFETY: as for `bp`, with `mr`.
                        let ap = unsafe { a.panel_ptr(ip).add(k0 * mr) };
                        let tile = (i0 * ldc + col0 + j0, rows, cols);
                        // SAFETY: `bp` holds `kc` rows of `nr` floats `ldb` apart (checked or built
                        // above), and the tile at `tile` lies inside `C` and is this task's alone.
                        unsafe { self.tile(isa, kc, ap, bp, ldb, tile, &mut edge, first) };
                    }
                }
                if k0 + kc == k {
                    let (i0, j0) = (pm0 * mr, g0 * nr);
                    let (rows, cols) = ((pm1 * mr).min(m) - i0, (g1 * nr).min(n) - j0);
                    let start = i0 * ldc + col0 + j0;
                    let span = (rows - 1) * ldc + cols;
                    assert!(start + span <= self.c_len, "C block out of bounds");
                    // SAFETY: the block is this task's alone and lies inside `c`.
                    let block = unsafe { std::slice::from_raw_parts_mut(base.add(start), span) };
                    epilogue.apply(block, ldc, i0, rows, col0 + j0, cols);
                }
            }
            k0 += kc;
        }
    }

    /// One `rows × cols` tile of `C` at `offset`, through `edge` when it is partial.
    ///
    /// # Safety
    /// As for [`Isa::kernel`], for a tile of `rows × cols` at `offset` inside `C`.
    #[allow(clippy::too_many_arguments)]
    unsafe fn tile(
        &self,
        isa: Isa,
        kc: usize,
        ap: *const f32,
        bp: *const f32,
        ldb: usize,
        (offset, rows, cols): (usize, usize, usize),
        edge: &mut [f32; 32 * 32],
        first: bool,
    ) {
        let (mr, nr, ldc) = (isa.mr(), isa.nr(), self.ldc);
        let base = self.out.get();
        debug_assert!(offset + (rows - 1) * ldc + cols <= self.c_len);
        if rows == mr && cols == nr {
            // SAFETY: forwarded from the caller.
            unsafe { isa.kernel(kc, ap, bp, ldb, base.add(offset), ldc, first) };
            return;
        }
        // SAFETY: row `r < rows` of the tile, `cols` floats inside `C`.
        let line = |r: usize| unsafe { std::slice::from_raw_parts_mut(base.add(offset + r * ldc), cols) };
        if !first {
            for r in 0..rows {
                edge[r * nr..r * nr + cols].copy_from_slice(line(r));
            }
        }
        // SAFETY: `edge` holds `mr × nr` floats with rows `nr` apart.
        unsafe { isa.kernel(kc, ap, bp, ldb, edge.as_mut_ptr(), nr, first) };
        for r in 0..rows {
            line(r).copy_from_slice(&edge[r * nr..r * nr + cols]);
        }
    }
}

/// Floats of `B` a column block should span, so it stays in the core's cache while every row
/// panel of `A` passes over it.
const BLOCK_FLOATS: usize = 16 * 1024;

/// `C (m×n, rows ldc apart) = A·B`, then the epilogue, for an `A` packed by [`pack_a`] and a
/// `k × n` operand `B` that is never materialized whole: tasks take blocks of `B`'s columns and
/// get each from `columns`, which either is `B` in place (`Rows`) or fills a block (`Fill`).
pub fn gemm_columns(a: &Packed, n: usize, columns: Columns<'_>, c: &mut [f32], ldc: usize, epilogue: &Epilogue<'_>) {
    let isa = isa_with(Some(a.panel), None);
    let (m, k) = (a.len, a.depth);
    if m == 0 || n == 0 {
        return;
    }
    assert!(ldc >= n && c.len() >= (m - 1) * ldc + n, "output too small");
    let nr = isa.nr();
    let cap = (BLOCK_FLOATS / k.max(1)).max(nr) / nr * nr;
    let wanted = if m * n * k < 1 << 16 { 1 } else { pool::width() * 3 };
    let block = n.div_ceil(wanted).next_multiple_of(nr).clamp(nr, cap);
    let out = OutPtr(c.as_mut_ptr());
    let c_len = c.len();
    let task = |index: usize| {
        let j0 = index * block;
        let cols = block.min(n - j0);
        let view = Block {
            isa,
            a,
            rows: 0..a.panels(),
            panels: 0..cols.div_ceil(nr),
            n: cols,
            col0: j0,
            out: &out,
            c_len,
            ldc,
        };
        let (data, ld) = match &columns {
            Columns::Rows { data, ld } => (&data[j0..], *ld),
            Columns::Fill(fill) => {
                let mut buffer = BLOCK_ROWS.take();
                buffer.resize(k * cols, 0.0);
                fill(j0, j0 + cols, &mut buffer[..k * cols]);
                run_on_rows(&view, &buffer, cols, true, epilogue);
                BLOCK_ROWS.set(buffer);
                return;
            }
        };
        run_on_rows(&view, data, ld, false, epilogue);
    };
    pool::run(n.div_ceil(block), &task);
}

/// A `B` read in place that is at most this large is likely still in cache from the operator that
/// wrote it; a larger one is packed a block at a time, which streams it faster.
const DIRECT_FLOATS: usize = 1 << 19;

/// Runs `view` over `B` rows `ld` apart: in place when they are in cache and the kernel reads
/// rows, otherwise packed first.
fn run_on_rows(view: &Block<'_>, data: &[f32], ld: usize, cached: bool, epilogue: &Epilogue<'_>) {
    if (cached || view.a.depth * ld <= DIRECT_FLOATS) && view.isa.reads_rows() {
        return view.run(&BSource::Rows { data, ld }, epilogue);
    }
    let (k, nr) = (view.a.depth, view.isa.nr());
    let mut packed = Packed::in_buffer(BLOCK_PANELS.take(), view.n, k, nr);
    pack_serial(Strided { data, rs: 1, cs: ld }, view.n, k, nr, packed.panels_mut());
    view.run(&BSource::Packed(&packed), epilogue);
    if let Some(buffer) = packed.into_buffer() {
        BLOCK_PANELS.set(buffer);
    }
}

/// The `B` operand of [`gemm_columns`].
pub enum Columns<'a> {
    /// `B` itself, `k` rows `ld` apart.
    Rows { data: &'a [f32], ld: usize },
    /// `fill(j0, j1, out)` writes columns `j0..j1` of `B` into `out` as `k` rows of `j1 - j0`.
    Fill(&'a (dyn Fn(usize, usize, &mut [f32]) + Sync)),
}

thread_local! {
    static BLOCK_ROWS: std::cell::Cell<Vec<f32>> = const { std::cell::Cell::new(Vec::new()) };
    static BLOCK_PANELS: std::cell::Cell<Vec<f32>> = const { std::cell::Cell::new(Vec::new()) };
}

/// `C (m×n) = A (m×k, strided) · B`, packing `A` on the way.
pub fn gemm_a(a: Strided<'_>, m: usize, b: &Packed, c: &mut [f32], ldc: usize, epilogue: &Epilogue<'_>) {
    let mr = isa_with(None, Some(b.panel)).mr();
    with_scratch(&SCRATCH_A, a, m, b.depth, mr, |packed| {
        gemm(packed, b, c, ldc, epilogue)
    });
}

/// A panels per task: half-precision B panels are widened once per task, so tasks over half
/// weights take more rows each to spread that cost over more products.
fn row_block(b: &Packed, mr: usize) -> usize {
    (if b.is_half() { 1024 } else { 128 } / mr).max(1)
}

/// Packed `A` floats a product keeps at once; a larger `A` is packed and multiplied a band of rows
/// at a time.
const A_BAND_FLOATS: usize = 1 << 22;

/// Rows of an `m`-row `A` [`gemm_a_in`] packs and multiplies by `b` at once: all of them, or a
/// whole number of the product's row blocks keeping the packed band under `A_BAND_FLOATS`. Rows
/// are independent and each tile sums its depth in the same order, so banding leaves `C` unchanged.
fn a_band_rows(m: usize, b: &Packed, mr: usize) -> usize {
    let block = row_block(b, mr) * mr;
    ((A_BAND_FLOATS / b.depth.max(1) / block).max(1) * block).min(m).max(1)
}

/// Floats [`gemm_a_in`] packs `A` into for `m` rows and `b`.
pub fn gemm_a_scratch_len(m: usize, b: &Packed) -> usize {
    let mr = isa_with(None, Some(b.panel)).mr();
    Packed::buffer_len(a_band_rows(m, b, mr), b.depth, mr)
}

/// [`gemm_a`] packing `A` into `scratch` (a recycled allocation whose contents do not matter) a
/// band of rows at a time, which it hands back so the caller's session rather than the calling
/// thread keeps it. The epilogue must not depend on the row.
pub fn gemm_a_in(
    a: Strided<'_>,
    m: usize,
    b: &Packed,
    c: &mut [f32],
    ldc: usize,
    epilogue: &Epilogue<'_>,
    scratch: Vec<f32>,
) -> Vec<f32> {
    debug_assert!(!matches!(epilogue.bias, Bias::Row(_)) && !matches!(epilogue.act, Act::PreluRow(_)));
    let mr = isa_with(None, Some(b.panel)).mr();
    let band = a_band_rows(m, b, mr);
    let mut scratch = scratch;
    for r0 in (0..m).step_by(band) {
        let rows = band.min(m - r0);
        let a = Strided {
            data: &a.data[r0 * a.rs..],
            ..a
        };
        let mut packed = Packed::in_buffer(scratch, rows, b.depth, mr);
        pack_into(a, rows, b.depth, mr, packed.panels_mut());
        gemm(&packed, b, &mut c[r0 * ldc..], ldc, epilogue);
        scratch = packed.into_buffer().unwrap_or_default();
    }
    scratch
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
            accumulate: false,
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

    #[test]
    fn streamed_packing_equals_packing_the_whole_weight() {
        let panel = isa().nr();
        for (k, n) in [(7, 5), (700, 413), (64, 4099), (3001, 90)] {
            let w: Vec<f32> = (0..k * n).map(|i| (i % 977) as f32 * 0.37 - 100.0).collect();
            let h: Vec<u16> = (0..k * n).map(|i| (i * 31 % 65_521) as u16).collect();
            for (rs, cs) in [(n, 1), (1, k)] {
                let mut block = Vec::new();
                let read = |start: usize, out: &mut [f32]| -> Result<(), ()> {
                    out.copy_from_slice(&w[start..start + out.len()]);
                    Ok(())
                };
                let streamed = pack_b_streamed(k, n, rs, cs, &mut block, read).unwrap();
                let whole = pack_b(&w, k, n, rs, cs);
                let size = n.div_ceil(panel) * k * panel;
                let panels = |p: &Packed| match &p.store {
                    Store::F32 { data, start } => data[*start..*start + size].to_vec(),
                    Store::F16(_) => unreachable!(),
                };
                assert_eq!(panels(&streamed), panels(&whole), "f32 {k}x{n} rs {rs}");
                let mut half_block = Vec::new();
                let read_half = |start: usize, out: &mut [u16]| -> Result<(), ()> {
                    out.copy_from_slice(&h[start..start + out.len()]);
                    Ok(())
                };
                let streamed = pack_b_half_streamed(k, n, rs, cs, &mut half_block, read_half).unwrap();
                let whole = pack_b_half(&h, k, n, rs, cs);
                let halves = |p: &Packed| match &p.store {
                    Store::F16(data) => data.clone(),
                    Store::F32 { .. } => unreachable!(),
                };
                assert_eq!(halves(&streamed), halves(&whole), "f16 {k}x{n} rs {rs}");
            }
        }
        assert!(!streams(4, 3, 6, 2), "a strided slice of a larger tensor is read whole");
    }
}
