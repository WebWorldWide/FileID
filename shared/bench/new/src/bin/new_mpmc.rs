use bench_util::{load_average, quantile, record};
use std::time::Instant;

#[allow(dead_code)]
#[path = "../../../../../platforms/windows/src/engine/src/util/mpmc.rs"]
mod mpmc;

fn main() {
    let args = bench_util::args();
    let (producers, consumers, messages, capacity) = (args[0].parse::<u64>().unwrap(), args[1].parse::<u64>().unwrap(), args[2].parse::<u64>().unwrap(), args[3].parse::<usize>().unwrap());
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(4).enable_all().build().unwrap();
    let load = load_average();
    let mut rates = Vec::new();
    for _ in 0..7 {
        let start = Instant::now();
        let total = runtime.block_on(async {
            let (tx, rx) = mpmc::bounded::<u64>(capacity);
            let per = messages / producers;
            let senders: Vec<_> = (0..producers)
                .map(|p| {
                    let tx = tx.clone();
                    tokio::spawn(async move {
                        for i in 0..per {
                            tx.send(p * per + i).await.unwrap();
                        }
                    })
                })
                .collect();
            drop(tx);
            let receivers: Vec<_> = (0..consumers)
                .map(|_| {
                    let rx = rx.clone();
                    tokio::spawn(async move {
                        let mut sum = 0u64;
                        while let Ok(v) = rx.recv().await {
                            sum = sum.wrapping_add(v);
                        }
                        sum
                    })
                })
                .collect();
            drop(rx);
            for s in senders {
                s.await.unwrap();
            }
            let mut total = 0u64;
            for r in receivers {
                total = total.wrapping_add(r.await.unwrap());
            }
            total
        });
        assert_eq!(total, (0..messages / producers * producers).sum::<u64>());
        rates.push(messages as f64 / start.elapsed().as_secs_f64());
    }
    record!("impl" => "in-house", "producers" => producers, "consumers" => consumers, "capacity" => capacity, "msgs_per_s" => quantile(&rates, 0.5),
        "runs" => rates.len(), "load_start" => load, "load_end" => load_average());
}
