use std::collections::BTreeMap;

fn main() {
    let path = std::env::args().nth(1).expect("model path");
    let bytes = std::fs::read(&path).unwrap();
    let model = fileid_nn::onnx::parse_model(&bytes).unwrap();
    let g = &model.graph;
    println!(
        "opset {} nodes {} initializers {}",
        model.opset,
        g.nodes.len(),
        g.initializers.len()
    );
    for i in &g.inputs {
        if !g.initializers.iter().any(|(n, _)| n == &i.name) {
            println!("input {} type {} {:?}", i.name, i.elem_type, i.dims);
        }
    }
    for o in &g.outputs {
        println!("output {} type {} {:?}", o.name, o.elem_type, o.dims);
    }
    let mut ops: BTreeMap<String, usize> = BTreeMap::new();
    let mut attrs: BTreeMap<String, std::collections::BTreeSet<String>> = BTreeMap::new();
    for n in &g.nodes {
        *ops.entry(format!(
            "{}{}",
            if n.domain.is_empty() {
                String::new()
            } else {
                format!("{}:", n.domain)
            },
            n.op_type
        ))
        .or_default() += 1;
        for a in &n.attributes {
            let v = match &a.value {
                fileid_nn::onnx::AttributeValue::Tensor(t) => format!("tensor{:?}{:?}", t.shape, t.dtype()),
                other => {
                    let s = format!("{other:?}");
                    s.chars().take(60).collect()
                }
            };
            attrs
                .entry(n.op_type.clone())
                .or_default()
                .insert(format!("{}={}", a.name, v));
        }
    }
    if let Some(range) = std::env::args().nth(2) {
        let (a, b) = range.split_once("..").unwrap();
        let (a, b): (usize, usize) = (a.parse().unwrap(), b.parse().unwrap());
        let inits: std::collections::HashMap<&str, &fileid_nn::tensor::Tensor> =
            g.initializers.iter().map(|(n, t)| (n.as_str(), t)).collect();
        for (i, n) in g.nodes.iter().enumerate().skip(a).take(b - a) {
            let ins: Vec<String> = n
                .inputs
                .iter()
                .map(|x| match inits.get(x.as_str()) {
                    Some(t) if t.len() <= 8 => format!("{x}={:?}", t.data),
                    Some(t) => format!("{x}{:?}", t.shape),
                    None => x.clone(),
                })
                .collect();
            let attrs: Vec<String> = n
                .attributes
                .iter()
                .map(|a| match &a.value {
                    fileid_nn::onnx::AttributeValue::Tensor(t) if t.len() <= 8 => format!("{}={:?}", a.name, t.data),
                    fileid_nn::onnx::AttributeValue::String(s) => format!("{}={}", a.name, String::from_utf8_lossy(s)),
                    v => format!("{}={:?}", a.name, v).chars().take(80).collect(),
                })
                .collect();
            println!(
                "{i} {} {:?} <- {} [{}]",
                n.op_type,
                n.outputs,
                ins.join(", "),
                attrs.join(" ")
            );
        }
        return;
    }
    let mut dtypes: BTreeMap<String, usize> = BTreeMap::new();
    for (_, t) in &g.initializers {
        *dtypes.entry(format!("{:?}", t.dtype())).or_default() += t.len();
    }
    println!("init elems by dtype {dtypes:?}");
    for (op, n) in &ops {
        let a: Vec<_> = attrs
            .get(op.rsplit(':').next().unwrap())
            .map(|s| s.iter().take(12).cloned().collect())
            .unwrap_or_default();
        println!("{n:5} {op} {}", a.join(" "));
    }
}
