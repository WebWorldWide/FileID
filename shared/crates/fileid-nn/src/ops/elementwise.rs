use super::broadcast::{self, Walk, for_each_run};
use super::{Arg, Ctx};
use crate::error::{Result, bail, ensure};
use crate::math;
use crate::tensor::{DType, Data, Tensor, numel};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Un {
    Relu,
    Sigmoid,
    Erf,
    Exp,
    Sqrt,
    Neg,
    Tanh,
    Reciprocal,
    /// `(x · (erf(x / divisor) + 1)) · 0.5`, the exact-GELU subgraph exporters emit.
    Gelu {
        divisor: f32,
    },
    /// `x · sigmoid(x · alpha)`.
    QuickGelu {
        alpha: f32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bin {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
    Equal,
    Less,
    Greater,
}

impl Bin {
    pub fn out_dtype(self, input: DType) -> DType {
        match self {
            Bin::Equal | Bin::Less | Bin::Greater => DType::Bool,
            _ => input,
        }
    }
}

impl Un {
    #[inline(always)]
    fn apply(self, x: f32) -> f32 {
        match self {
            Un::Relu => x.max(0.0),
            Un::Sigmoid => math::sigmoid(x),
            Un::Erf => math::erf(x),
            Un::Exp => math::exp(x),
            Un::Sqrt => x.sqrt(),
            Un::Neg => -x,
            Un::Tanh => 1.0 - 2.0 / (math::exp(2.0 * x) + 1.0),
            Un::Reciprocal => 1.0 / x,
            Un::Gelu { divisor } => (x * (math::erf(x / divisor) + 1.0)) * 0.5,
            Un::QuickGelu { alpha } => x * math::sigmoid(x * alpha),
        }
    }
}

fn map_in_place(data: &mut [f32], f: impl Fn(f32) -> f32 + Sync + Copy) {
    for_each_run(data, 4096, &|_, run| run.iter_mut().for_each(|v| *v = f(*v)));
}

pub fn unary(ctx: &mut Ctx, op: Un, x: Arg<'_>) -> Result<Tensor> {
    let (shape, mut data) = match x.take_f32() {
        Ok(owned) => owned,
        Err(x) => {
            let t = x.t();
            if let Data::I64(v) = &t.data {
                ensure!(op == Un::Neg, "{op:?} on integers is not supported");
                return Ok(Tensor::i64(t.shape.clone(), v.iter().map(|v| -v).collect()));
            }
            let src = t.as_f32()?;
            let mut out = ctx.alloc(src.len());
            out.copy_from_slice(src);
            (t.shape.clone(), out)
        }
    };
    macro_rules! go {
        ($op:expr) => {{
            let op = $op;
            map_in_place(&mut data, move |v| op.apply(v))
        }};
    }
    match op {
        Un::Relu => map_in_place(&mut data, |v| v.max(0.0)),
        Un::Sigmoid => map_in_place(&mut data, math::sigmoid),
        Un::Erf => map_in_place(&mut data, math::erf),
        Un::Exp => map_in_place(&mut data, math::exp),
        Un::Sqrt => map_in_place(&mut data, f32::sqrt),
        Un::Gelu { divisor } => map_in_place(&mut data, move |x| (x * (math::erf(x / divisor) + 1.0)) * 0.5),
        Un::QuickGelu { alpha } => map_in_place(&mut data, move |x| x * math::sigmoid(x * alpha)),
        other => go!(other),
    }
    Ok(Tensor::f32(shape, data))
}

#[inline(always)]
fn arith(op: Bin, x: f32, y: f32) -> f32 {
    match op {
        Bin::Add => x + y,
        Bin::Sub => x - y,
        Bin::Mul => x * y,
        Bin::Div => x / y,
        Bin::Pow => x.powf(y),
        _ => unreachable!(),
    }
}

/// `dst[i] = f(dst[i], other[j])` where `dst` already has the output shape.
fn assign<B: Copy + Sync>(
    dst: &mut [f32],
    shape: &[usize],
    other: &[B],
    other_shape: &[usize],
    f: impl Fn(f32, B) -> f32 + Sync,
) {
    let walk = Walk::new(shape, &[shape, other_shape]);
    let inner = walk.inner();
    let so = walk.inner_strides()[1];
    for_each_run(dst, inner, &|index, run| {
        let o = walk.offsets(index)[1];
        if so == 1 {
            run.iter_mut()
                .zip(&other[o..o + inner])
                .for_each(|(d, y)| *d = f(*d, *y));
        } else if so == 0 {
            let y = other[o];
            run.iter_mut().for_each(|d| *d = f(*d, y));
        } else {
            run.iter_mut()
                .enumerate()
                .for_each(|(i, d)| *d = f(*d, other[o + i * so]));
        }
    });
}

fn f32_binary(ctx: &mut Ctx, op: Bin, a: Arg<'_>, b: Arg<'_>, out_shape: &[usize]) -> Result<Tensor> {
    if op == Bin::Pow
        && let Some(&e) = b.t().as_f32()?.first()
        && b.t().len() == 1
        && (e == 2.0 || e == 0.5 || e == 1.0)
    {
        let x = a;
        let t = x.t();
        ensure!(t.shape.as_slice() == out_shape, "Pow by a scalar keeps the shape");
        let mut out = match x.take_f32() {
            Ok((_, v)) => v,
            Err(x) => x.t().as_f32()?.to_vec(),
        };
        match e {
            2.0 => map_in_place(&mut out, |v| v * v),
            0.5 => map_in_place(&mut out, f32::sqrt),
            _ => {}
        }
        return Ok(Tensor::f32(out_shape.to_vec(), out));
    }
    let a_full = a.t().shape.as_slice() == out_shape;
    let b_full = b.t().shape.as_slice() == out_shape;
    if a_full && matches!(a, Arg::Own(_)) {
        let (_, mut dst) = a
            .take_f32()
            .map_err(|_| crate::Error::new("binary: operand is not f32"))?;
        let tb = b.t();
        assign(&mut dst, out_shape, tb.as_f32()?, &tb.shape, move |x, y| {
            arith(op, x, y)
        });
        ctx.reclaim(b);
        return Ok(Tensor::f32(out_shape.to_vec(), dst));
    }
    if b_full && matches!(b, Arg::Own(_)) {
        let (_, mut dst) = b
            .take_f32()
            .map_err(|_| crate::Error::new("binary: operand is not f32"))?;
        let ta = a.t();
        assign(&mut dst, out_shape, ta.as_f32()?, &ta.shape, move |y, x| {
            arith(op, x, y)
        });
        ctx.reclaim(a);
        return Ok(Tensor::f32(out_shape.to_vec(), dst));
    }
    let (ta, tb) = (a.t(), b.t());
    let mut out = ctx.alloc(numel(out_shape));
    broadcast::binary(
        ta.as_f32()?,
        &ta.shape,
        tb.as_f32()?,
        &tb.shape,
        &mut out,
        out_shape,
        |x, y| arith(op, x, y),
    );
    ctx.reclaim(a);
    ctx.reclaim(b);
    Ok(Tensor::f32(out_shape.to_vec(), out))
}

pub fn binary(ctx: &mut Ctx, op: Bin, a: Arg<'_>, b: Arg<'_>, out_shape: &[usize]) -> Result<Tensor> {
    let (da, db) = (a.t().dtype(), b.t().dtype());
    let n = numel(out_shape);
    match op {
        Bin::Equal | Bin::Less | Bin::Greater => {
            let (ta, tb) = (a.t(), b.t());
            let mut out = vec![false; n];
            match (&ta.data, &tb.data) {
                (Data::F32(x), Data::F32(y)) => {
                    broadcast::binary(x, &ta.shape, y, &tb.shape, &mut out, out_shape, |x, y| match op {
                        Bin::Equal => x == y,
                        Bin::Less => x < y,
                        _ => x > y,
                    })
                }
                (Data::I64(x), Data::I64(y)) => {
                    broadcast::binary(x, &ta.shape, y, &tb.shape, &mut out, out_shape, |x, y| {
                        compare(op, x.cmp(&y))
                    })
                }
                (Data::Bool(x), Data::Bool(y)) => {
                    broadcast::binary(x, &ta.shape, y, &tb.shape, &mut out, out_shape, |x, y| {
                        compare(op, x.cmp(&y))
                    })
                }
                _ => bail!("{op:?} of {da:?} and {db:?}"),
            }
            Ok(Tensor::bool(out_shape.to_vec(), out))
        }
        _ => match (da, db) {
            (DType::F32, DType::F32) => f32_binary(ctx, op, a, b, out_shape),
            (DType::I64, DType::I64) => {
                let (ta, tb) = (a.t(), b.t());
                let mut out = vec![0i64; n];
                let f = |x: i64, y: i64| -> i64 {
                    match op {
                        Bin::Add => x.wrapping_add(y),
                        Bin::Sub => x.wrapping_sub(y),
                        Bin::Mul => x.wrapping_mul(y),
                        Bin::Div => x.checked_div(y).unwrap_or(0),
                        Bin::Pow => x.checked_pow(u32::try_from(y).unwrap_or(0)).unwrap_or(0),
                        _ => 0,
                    }
                };
                broadcast::binary(ta.as_i64()?, &ta.shape, tb.as_i64()?, &tb.shape, &mut out, out_shape, f);
                Ok(Tensor::i64(out_shape.to_vec(), out))
            }
            _ => bail!("{op:?} of {da:?} and {db:?} is not supported"),
        },
    }
}

fn compare(op: Bin, ordering: std::cmp::Ordering) -> bool {
    match op {
        Bin::Equal => ordering.is_eq(),
        Bin::Less => ordering.is_lt(),
        _ => ordering.is_gt(),
    }
}

pub fn where_(ctx: &mut Ctx, cond: &Tensor, a: &Tensor, b: &Tensor, out_shape: &[usize]) -> Result<Tensor> {
    let c = cond.as_bool()?;
    match (&a.data, &b.data) {
        (Data::F32(x), Data::F32(y)) => {
            let mut out = ctx.alloc(numel(out_shape));
            broadcast::ternary(
                (c, &cond.shape),
                (x, &a.shape),
                (y, &b.shape),
                &mut out,
                out_shape,
                |c, x, y| if c { x } else { y },
            );
            Ok(Tensor::f32(out_shape.to_vec(), out))
        }
        (Data::I64(x), Data::I64(y)) => {
            let mut out = vec![0i64; numel(out_shape)];
            broadcast::ternary(
                (c, &cond.shape),
                (x, &a.shape),
                (y, &b.shape),
                &mut out,
                out_shape,
                |c, x, y| if c { x } else { y },
            );
            Ok(Tensor::i64(out_shape.to_vec(), out))
        }
        _ => bail!("Where of {:?} and {:?} is not supported", a.dtype(), b.dtype()),
    }
}

pub fn cast(x: Arg<'_>, to: DType) -> Tensor {
    if x.t().dtype() == to {
        return x.into_owned();
    }
    let t = x.t();
    let data = match (&t.data, to) {
        (Data::F32(v), DType::I64) => Data::I64(v.iter().map(|x| *x as i64).collect()),
        (Data::F32(v), DType::Bool) => Data::Bool(v.iter().map(|x| *x != 0.0).collect()),
        (Data::I64(v), DType::F32) => Data::F32(v.iter().map(|x| *x as f32).collect()),
        (Data::I64(v), DType::Bool) => Data::Bool(v.iter().map(|x| *x != 0).collect()),
        (Data::Bool(v), DType::F32) => Data::F32(v.iter().map(|x| f32::from(u8::from(*x))).collect()),
        (Data::Bool(v), DType::I64) => Data::I64(v.iter().map(|x| i64::from(*x)).collect()),
        (data, _) => data.clone(),
    };
    Tensor {
        shape: t.shape.clone(),
        data,
    }
}

pub fn prelu(ctx: &mut Ctx, x: Arg<'_>, slope: &[f32], slope_shape: &[usize]) -> Result<Tensor> {
    let shape = x.t().shape.clone();
    ensure!(
        broadcast::shape(&shape, slope_shape)? == shape,
        "PRelu slope {slope_shape:?} does not fit {shape:?}"
    );
    let mut data = match x.take_f32() {
        Ok((_, v)) => v,
        Err(x) => {
            let mut out = ctx.alloc(x.t().len());
            out.copy_from_slice(x.t().as_f32()?);
            out
        }
    };
    assign(
        &mut data,
        &shape,
        slope,
        slope_shape,
        |v, s| if v < 0.0 { v * s } else { v },
    );
    Ok(Tensor::f32(shape, data))
}

/// Per-channel `x · scale + shift` along axis 1.
pub fn affine(ctx: &mut Ctx, x: Arg<'_>, scale: &[f32], shift: &[f32]) -> Result<Tensor> {
    let shape = x.t().shape.clone();
    ensure!(
        shape.len() >= 2 && shape[1] == scale.len() && scale.len() == shift.len(),
        "per-channel parameters do not fit {shape:?}"
    );
    let mut data = match x.take_f32() {
        Ok((_, v)) => v,
        Err(x) => {
            let mut out = ctx.alloc(x.t().len());
            out.copy_from_slice(x.t().as_f32()?);
            out
        }
    };
    let channels = shape[1];
    let inner: usize = shape[2..].iter().product();
    for_each_run(&mut data, inner.max(1), &|index, run| {
        let c = index % channels;
        let (s, b) = (scale[c], shift[c]);
        run.iter_mut().for_each(|v| *v = *v * s + b);
    });
    Ok(Tensor::f32(shape, data))
}
