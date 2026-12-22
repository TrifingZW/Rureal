//! CLI entry point for Rureal host-independent microbenchmarks.

use std::process::ExitCode;

use rureal_benchmarks::{BenchConfig, run_benchmarks};

fn usage() {
    println!(
        "rureal-benchmarks [--quick]\n\n\
         --quick    use a short iteration budget (CI-friendly)\n\n\
         Environment overrides:\n\
         RUREAL_BENCH_ITERS    iterations per sample\n\
         RUREAL_BENCH_SAMPLES  measured samples per benchmark\n\
         RUREAL_BENCH_WARMUP   warmup iterations per benchmark"
    );
}

fn main() -> ExitCode {
    let mut config = BenchConfig::standard();
    for argument in std::env::args().skip(1) {
        match argument.as_str() {
            "--quick" => config = BenchConfig::quick(),
            "--help" | "-h" => {
                usage();
                return ExitCode::SUCCESS;
            }
            unknown => {
                eprintln!("unknown argument: {unknown}");
                usage();
                return ExitCode::FAILURE;
            }
        }
    }
    config.apply_env();

    println!("rureal-benchmarks: host-independent lower bounds (not live Unreal timings)");
    println!(
        "iterations_per_sample={} samples={} warmup={}",
        config.iterations, config.samples, config.warmup
    );
    for record in run_benchmarks(&config) {
        println!("{}", record.line());
    }
    println!(
        "note: property handle/function handle entries measure validation and \
         unavailable-host error paths; slot packing lower-bounds generated call frames"
    );
    ExitCode::SUCCESS
}
