//! PLUGIN_NAME 的 Rureal 脚本模块。

use rureal::prelude::*;

#[entry(bindings = ue)]
fn on_load(context: &mut InitContext) {
    context.log_info("PLUGIN_NAME online");
}
