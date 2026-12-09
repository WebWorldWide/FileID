//! fileid-nn, used the way the engine's `models/inference.rs` uses it.
use std::sync::Arc;

use bench_util::nn::{Input, Runtime};

struct Nn;

impl Runtime for Nn {
    type Model = Arc<fileid_nn::Model>;
    type Session = fileid_nn::Session;

    fn load(&self, path: &str, _inputs: &[Input]) -> Self::Model {
        Arc::new(fileid_nn::Model::load(path).unwrap())
    }

    fn session(&self, model: &Self::Model) -> Self::Session {
        fileid_nn::Session::new(model.clone())
    }

    fn run(&self, session: &mut Self::Session, inputs: &[Input]) -> Vec<Vec<f32>> {
        let tensors = inputs
            .iter()
            .map(|input| match input {
                Input::F32(shape, data) => fileid_nn::Tensor::f32(shape.clone(), data.clone()),
                Input::I64(shape, data) => fileid_nn::Tensor::i64(shape.clone(), data.clone()),
            })
            .collect();
        session
            .run(tensors)
            .unwrap()
            .into_iter()
            .map(|t| t.to_f32_vec())
            .collect()
    }
}

fn main() {
    fileid_nn::set_threads(bench_util::args()[3].parse().unwrap());
    bench_util::nn::main("fileid-nn", &Nn);
}
