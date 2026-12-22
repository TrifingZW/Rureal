//! 仅供独立投放的 Editor 基准模块。不依赖项目 ATestRustActor 的属性或组件。

use rureal::prelude::*;

#[entry]
fn on_load(context: &mut InitContext) {
    context.log_info("Rureal ProcessEvent benchmark fixture online");
}

#[uclass(base = "/Script/Engine.Actor")]
#[derive(Default)]
struct ARurealBenchmarkActor {}

// 实例方法走真实的生成跳板和反向编组；不要换成静态函数或手工注册的测试回调。
#[ufunction]
impl ARurealBenchmarkActor {
    fn benchmark_noop(&self) {}

    fn benchmark_value(&self, value: i32) -> i32 {
        value
    }

    fn bump_i32(&self, value: &mut i32) {
        *value += 1;
    }

    fn write_out_i32(&self, #[out] value: &mut i32) {
        *value = 0x5a5a;
    }

    fn benchmark_string(&self, value: String) -> String {
        value
    }

    fn benchmark_string_out(&self, value: String, #[out] output: &mut String) {
        *output = value;
    }

    fn benchmark_mixed(&self, input: i32, value: &mut i32, #[out] output: &mut i32) -> i32 {
        *value ^= input;
        *output = !*value;
        input ^ *output
    }

    fn benchmark_matrix(&self, value: FMatrix) -> FMatrix {
        value
    }

    fn benchmark_strings(&self, value: &mut RsArray<String>) {
        value.reverse();
    }

    fn benchmark_batch(&self, value: &mut RsArray<i32>) {
        for item in value.iter_mut() {
            *item += 1;
        }
    }
}

// Keep the generated ABI-fingerprint export from rureal-engine linked into this cdylib.
#[used]
static _RUREAL_BENCHMARK_FINGERPRINT_LINK: extern "C" fn() -> *const ::core::ffi::c_char =
    rureal_engine::rureal_generated_abi_fingerprint;
