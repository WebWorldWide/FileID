//! tract 0.23.11, compiled the way the engine's `models/inference.rs` did before fileid-nn: fixed input facts (a symbolic sequence for BGE),
//! decluttered, f16 graphs widened to f32, optimized, on tract's named multithread executor.
use std::sync::Arc;

use bench_util::nn::{Input, Runtime};
use tract_onnx::prelude::*;

struct Tract;

impl Runtime for Tract {
    type Model = Arc<TypedRunnableModel>;
    type Session = TypedSimpleState;

    fn load(&self, path: &str, inputs: &[Input]) -> Self::Model {
        let mut model = tract_onnx::onnx().model_for_path(path).unwrap();
        let sequence: TDim = model.sym("S").into();
        for (index, input) in inputs.iter().enumerate() {
            let dims = |shape: &[usize]| -> Vec<TDim> {
                shape
                    .iter()
                    .enumerate()
                    .map(|(axis, d)| {
                        if path.contains("bge") && axis == 1 {
                            sequence.clone()
                        } else {
                            TDim::from(*d)
                        }
                    })
                    .collect()
            };
            let fact = match input {
                Input::F32(shape, _) => InferenceFact::dt_shape(f32::datum_type(), dims(shape)),
                Input::I64(shape, _) => InferenceFact::dt_shape(i64::datum_type(), dims(shape)),
            };
            model.set_input_fact(index, fact).unwrap();
        }
        let typed = model.into_typed().unwrap().into_decluttered().unwrap();
        let half = f16::datum_type();
        let typed = if typed
            .nodes()
            .iter()
            .any(|n| n.outputs.iter().any(|o| o.fact.datum_type == half))
        {
            tract_onnx::tract_core::transform::get_transform("f16_to_f32")
                .unwrap()
                .unwrap()
                .transform_into(typed)
                .unwrap()
        } else {
            typed
        };
        typed.into_optimized().unwrap().into_runnable().unwrap()
    }

    fn session(&self, model: &Self::Model) -> Self::Session {
        model.spawn().unwrap()
    }

    fn run(&self, session: &mut Self::Session, inputs: &[Input]) -> Vec<Vec<f32>> {
        let values = inputs
            .iter()
            .map(|input| match input {
                Input::F32(shape, data) => TValue::from(Tensor::from_shape(shape, data).unwrap()),
                Input::I64(shape, data) => TValue::from(Tensor::from_shape(shape, data).unwrap()),
            })
            .collect();
        let outputs = session.run(values).unwrap();
        outputs
            .iter()
            .map(|o| o.to_plain_array_view::<f32>().unwrap().iter().copied().collect())
            .collect()
    }
}

fn main() {
    let threads: usize = bench_util::args()[3].parse().unwrap();
    if threads > 1 {
        tract_linalg::multithread::set_default_executor(tract_linalg::multithread::Executor::multithread_with_name(
            threads,
            "fileid-tract",
        ));
    }
    bench_util::nn::main("tract", &Tract);
}
