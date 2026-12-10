//! A normally staged module for the isolated Win64 host shutdown fixture.

#[derive(Default)]
#[rureal::uclass(base = "/Script/CoreUObject.Object")]
struct URurealCallbackUnloadFixture {}

#[rureal::ufunction]
impl URurealCallbackUnloadFixture {
    fn ping() -> i32 {
        42
    }
}

#[rureal::entry]
fn on_load(_context: &mut rureal::core::InitContext) {}
