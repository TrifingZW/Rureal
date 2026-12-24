//! Project script fixture used by the Rureal automation suite.
#![allow(non_snake_case)]

use std::ffi::CString;
use ue::rureal_tests::URsDelegateTestListener;

use rureal::core::script::delegate::{self, CheckedSignature, SlotType};
use rureal::prelude::*;
use rureal::sys::{
    RsScriptValue as ScriptValue, SCRIPT_TYPE_INT32, SCRIPT_TYPE_MAP, SCRIPT_TYPE_STRING,
};
use ue::rureal_tests::{
    URsReferenceDelegateInterface, URsReferenceDelegateTestOwner,
    URsReferenceMulticastTestOwner, URsReferenceSparseTestOwner,
};
use ue::engine::AActor;

#[entry(bindings = ue)]
fn on_load(context: &mut InitContext) {
    context.log_info("rureal_test_fixtures online");
}

#[uenum]
#[derive(Default, Clone, Copy, PartialEq, Eq, Hash)]
enum ETestRustColor {
    #[default]
    #[meta(DisplayName = "Red")]
    Red,
    Green,
    Blue,
}


#[ustruct]
#[repr(C)]
#[derive(Default, Clone, Copy, PartialEq)]
struct FTestRustPoint {
    #[uproperty]
    x: f32,
    #[uproperty]
    y: f32,
}

// SAFETY: fixed-size, repr(C), no references or ownership state.
unsafe impl rureal::core::script::structure::ScriptStructBlittable for FTestRustPoint {}

#[ustruct]
#[repr(C)]
#[derive(Default, Clone, Copy)]
struct FTestRustPointAlt {
    #[uproperty]
    x: f32,
    #[uproperty]
    y: f32,
}

// SAFETY: fixed-size, repr(C), no references or ownership state.
unsafe impl rureal::core::script::structure::ScriptStructBlittable for FTestRustPointAlt {}

#[ustruct]
#[repr(C)]
#[derive(Default, Clone, Copy)]
struct FTestRustWide {
    #[uproperty]
    Signed: i64,
    #[uproperty]
    Unsigned: u64,
}

// SAFETY: fixed-size, repr(C), no references or ownership state.
unsafe impl rureal::core::script::structure::ScriptStructBlittable for FTestRustWide {}

#[ustruct]
#[derive(Default, Clone)]
struct FWritebackStruct {
    #[uproperty]
    number: i32,
    #[uproperty]
    strings: RsArray<String>,
}

#[ustruct]
#[derive(Default, Clone)]
struct FEnumFields {
    #[uproperty]
    values: RsArray<ETestRustColor>,
}

static ENUM_BODY_COUNT: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

fn enum_body_count() -> u32 {
    ENUM_BODY_COUNT.fetch_add(1, core::sync::atomic::Ordering::Relaxed) + 1
}

#[uinterface]
trait ITestRustProbe {
    fn probe_value(&self, value: i32) -> i32;
}

#[uclass(
    base = "/Script/Engine.Actor",
    config_file = "RurealTest",
    meta(ShortToolTip = "Rust actor used by the Rureal smoke tests.")
)]
struct ATestRustActor {
    #[uproperty(meta(
        DisplayName = "Counter",
        Category = "Gameplay",
        ClampMin = "0",
        Keywords = "counter,score"
    ))]
    counter: i32,
    #[uproperty]
    counter32: u32,
    #[uproperty]
    optional_color: Option<ETestRustColor>,
    #[uproperty]
    optional_text: Option<FText>,
    #[uproperty(root_component, struct_path = "/Script/Engine.StaticMeshComponent")]
    mesh: UObj,
    #[uproperty(struct_path = "/Script/RurealGenerated.FTestRustWide")]
    wide: FTestRustWide,
    #[uproperty(struct_path = "/Script/RurealGenerated.FWritebackStruct")]
    writeback_struct: FWritebackStruct,
    #[uproperty]
    writeback_map: RsMap<i32, FText>,
    #[uproperty]
    writeback_set: RsSet<String>,
}

impl Default for ATestRustActor {
    fn default() -> Self {
        Self {
            counter: 0,
            counter32: 0,
            optional_color: None,
            optional_text: None,
            mesh: UObj::from_id(0),
            wide: FTestRustWide::default(),
            writeback_struct: FWritebackStruct::default(),
            writeback_map: RsMap::new(),
            writeback_set: RsSet::new(),
        }
    }
}

#[ufunction]
impl ATestRustActor {
    fn ping(&self) -> i32 {
        1
    }

    #[ufunction(event)]
    fn receive_begin_play(&mut self) {}

    #[ufunction(event)]
    fn receive_tick(&mut self, delta_seconds: f32) {
        let _ = delta_seconds;
    }

    #[ufunction(meta(CPP_Default_Amount = "1"))]
    fn add_to_counter(&mut self, amount: i32) {
        self.counter += amount;
    }

    fn bump_i32(&self, value: &mut i32) {
        *value += 1;
    }

    fn double_value(&self, value: i32) -> i32 {
        value * 2
    }

    fn write_out_i32(&self, #[out] value: &mut i32) {
        *value = 0x5a5a;
    }

    fn is_out_marker_i32(&self, value: i32) -> i32 {
        i32::from(value == 0x5a5a)
    }

    fn add_points(&self, left: FTestRustPoint, right: FTestRustPoint) -> FTestRustPoint {
        FTestRustPoint {
            x: left.x + right.x,
            y: left.y + right.y,
        }
    }

    fn sum_point(&self, point: &FTestRustPoint) -> f32 {
        point.x + point.y
    }

    fn translate_point(&self, point: &mut FTestRustPoint) {
        point.x += 1.0;
        point.y -= 1.0;
    }

    fn echo_color(&self, color: ETestRustColor) -> ETestRustColor {
        color
    }

    fn optional_color_roundtrip(&self, value: Option<ETestRustColor>) -> Option<ETestRustColor> {
        value
    }

    /// 静态 Blueprint 函数探针。
    fn static_metadata_probe(value: i32) -> i32 {
        value + 7
    }

    fn echo_wide(&self, value: i64) -> i64 {
        value
    }

    fn echo_unsigned(&self, value: u64) -> u64 {
        value
    }

    fn sum_wide(&self, values: &RsArray<i64>) -> i64 {
        values.iter().copied().sum()
    }

    fn map_roundtrip(&self, _values: &mut RsMap<String, i64>) {}

    fn bump_adjacent_wide_map_keys(&self, values: &mut RsMap<i64, i32>) {
        for (key, value) in values.iter_mut() {
            *value += if *key > 9_007_199_254_740_992 { 2 } else { 1 };
        }
    }

    fn color_array(&self, _colors: &mut RsArray<ETestRustColor>) {}

    fn read_counter32(&self) -> u32 {
        self.counter32
    }

    fn echo_u32(&self, value: u32) -> u32 {
        value
    }

    fn bump_u32(&self, value: &mut u32) {
        *value = value.wrapping_add(1);
    }

    fn write_out_u32(&self, #[out] value: &mut u32) {
        *value = 0xA5A5A5A5;
    }

    fn echo_optional_wide(&self, value: Option<i64>) -> Option<i64> {
        value
    }

    fn echo_optional_unsigned(&self, value: Option<u64>) -> Option<u64> {
        value
    }

    fn echo_object(&self, value: UObj) -> UObj {
        UObj::from_id(value.id())
    }

    fn echo_weak(&self, value: WeakObjectPtr) -> WeakObjectPtr {
        value
    }

    fn echo_lazy(&self, value: LazyObjectPtr) -> LazyObjectPtr {
        value
    }

    fn weak_alive(&self, value: WeakObjectPtr) -> bool {
        value.is_valid()
    }

    fn id_alive(&self, value: u64) -> bool {
        UObj::<()>::from_id(value).is_valid()
    }

    fn read_wide(&self) -> i64 {
        self.wide.Signed
    }

    fn read_wide_unsigned(&self) -> u64 {
        self.wide.Unsigned
    }

    fn numbers(&self) -> RsArray<i32> {
        [3, 5].into_iter().collect()
    }

    fn labels(&self) -> RsMap<String, i32> {
        let mut labels = RsMap::new();
        labels.insert("Alpha".to_owned(), 1);
        labels
    }

    fn tags(&self) -> RsSet<String> {
        let mut tags = RsSet::new();
        tags.insert("Beta".to_owned());
        tags
    }

    fn probe_text_roundtrip(&self, value: FText, #[out] rust_display: &mut String) -> FText {
        *rust_display = value.as_str().to_owned();
        value
    }

    fn probe_optional_text_and_array(
        &self,
        value: Option<FText>,
        texts: &mut RsArray<FText>,
    ) -> Option<FText> {
        texts.reverse();
        value
    }

    fn call_interface_on(&self, target: u64, value: i32) -> i32 {
        let interface = UInterface::<dyn ITestRustProbe>::from_id(target);
        match interface.call("ProbeValue", &[DelegateValue::I32(value)]) {
            Some(InterfaceResult::I32(result)) => result,
            _ => -1,
        }
    }

    fn probe_array_writeback(&self, values: &mut RsArray<String>, fail: bool) -> i32 {
        values.clear();
        values.push("first".to_owned());
        values.push("second".to_owned());
        if fail {
            values.push("bad\0value".to_owned());
        }
        73
    }

    fn probe_string_map_writeback(
        &self,
        values: &mut RsMap<String, String>,
        fail: bool,
        empty: bool,
    ) -> i32 {
        values.clear();
        if !empty {
            values.insert(String::new(), "old-\u{e9}-\u{6587}\u{1f680}".to_owned());
            values.insert("\u{6587}\u{1f680}".to_owned(), String::new());
            values.insert("kept".to_owned(), "unchanged".to_owned());
        }
        if fail {
            values.insert("bad".to_owned(), "bad\0value".to_owned());
        }
        73
    }

    fn probe_string_set_writeback(
        &self,
        values: &mut RsSet<String>,
        fail: bool,
        empty: bool,
    ) -> i32 {
        values.clear();
        if !empty {
            values.insert("kept".to_owned());
            if fail {
                values.insert("seed-\u{1f680}".to_owned());
                values.insert("bad\0value".to_owned());
            } else {
                values.insert(String::new());
                values.insert("\u{6587}\u{1f680}".to_owned());
            }
        }
        73
    }

    fn probe_unsigned_map_writeback(
        &self,
        values: &mut RsMap<u64, String>,
        fail: bool,
        empty: bool,
    ) -> i32 {
        values.clear();
        if !empty {
            values.insert(u64::MAX - 1, "A-low".to_owned());
            values.insert(u64::MAX, "B-high".to_owned());
        }
        if fail {
            values.insert(0, "bad\0value".to_owned());
        }
        73
    }

    fn probe_array_return_staging(
        value: &mut String,
        reject_return: bool,
        #[out] output: &mut String,
    ) -> RsArray<String> {
        if reject_return {
            return ["first".to_owned(), "bad\0second".to_owned()]
                .into_iter()
                .collect();
        }
        *output = "written-out".to_owned();
        *value = "caller-ref-updated".to_owned();
        ["first".to_owned(), "second".to_owned()]
            .into_iter()
            .collect()
    }

    fn probe_container_output_staging(
        values: &mut RsMap<i32, String>,
        #[out] output: &mut RsSet<String>,
        reject_return: bool,
    ) -> RsArray<String> {
        if reject_return {
            return ["ret-first".to_owned(), "bad\0second".to_owned()]
                .into_iter()
                .collect();
        }
        values.insert(1, "caller-a-ref".to_owned());
        values.insert(2, "caller-b-ref".to_owned());
        values.insert(99, "added".to_owned());
        output.insert("out-first".to_owned());
        output.insert("out-second".to_owned());
        ["ret-first".to_owned(), "ret-second".to_owned()]
            .into_iter()
            .collect()
    }

    fn probe_map_return_staging(
        value: &mut String,
        #[out] output: &mut String,
        reject_return: bool,
    ) -> RsMap<i32, String> {
        let mut result = RsMap::new();
        result.insert(11, "first".to_owned());
        if reject_return {
            result.insert(22, "bad\0second".to_owned());
            return result;
        }
        result.insert(22, "second".to_owned());
        *value = "caller-ref-updated".to_owned();
        *output = "written-out".to_owned();
        result
    }

    fn probe_wide_set_return(
        value: &mut String,
        #[out] output: &mut String,
        empty: bool,
    ) -> RsSet<u64> {
        *value = "caller-ref-updated".to_owned();
        *output = "written-out".to_owned();
        let mut result = RsSet::new();
        if !empty {
            result.insert(u64::MAX - 1);
            result.insert(u64::MAX);
        }
        result
    }

    fn probe_struct_property_writeback(
        &mut self,
        fail: bool,
        empty: bool,
        #[out] output: &mut i32,
    ) -> i32 {
        if fail {
            self.writeback_struct.number = 17;
            self.writeback_struct.strings.clear();
            self.writeback_struct.strings.push("first".to_owned());
            self.writeback_struct.strings.push("bad\0second".to_owned());
            return 73;
        }
        self.writeback_struct.number = if empty { 29 } else { 17 };
        self.writeback_struct.strings.clear();
        if !empty {
            self.writeback_struct.strings.push("first".to_owned());
            self.writeback_struct.strings.push("second".to_owned());
        }
        *output = 0x5A5A;
        73
    }

    fn probe_map_property_writeback(
        &mut self,
        fail: bool,
        empty: bool,
        #[out] output: &mut i32,
    ) -> i32 {
        self.writeback_map.clear();
        if !empty {
            self.writeback_map.insert(11, FText::new("first"));
            self.writeback_map.insert(22, FText::new("second"));
        }
        if fail {
            self.writeback_map.insert(11, FText::new("bad\0value"));
            return 73;
        }
        *output = 0x5A5A;
        73
    }

    fn probe_set_property_writeback(
        &mut self,
        fail: bool,
        empty: bool,
        #[out] output: &mut i32,
    ) -> i32 {
        self.writeback_set.clear();
        if !empty {
            self.writeback_set.insert("first".to_owned());
            self.writeback_set.insert("second".to_owned());
        }
        if fail {
            self.writeback_set.insert("bad\0value".to_owned());
            return 73;
        }
        *output = 0x5A5A;
        73
    }

    fn enum_container_body_count() -> u32 {
        ENUM_BODY_COUNT.load(core::sync::atomic::Ordering::Relaxed)
    }

    fn probe_enum_map_key(values: &mut RsMap<ETestRustColor, i32>) -> i32 {
        values.clear();
        enum_body_count();
        719
    }

    fn probe_enum_map_value(values: &mut RsMap<i32, ETestRustColor>) -> i32 {
        values.clear();
        enum_body_count();
        11
    }

    fn probe_enum_set_element(values: &mut RsSet<ETestRustColor>) -> i32 {
        values.clear();
        enum_body_count();
        5
    }

    fn probe_container_reference_read(
        values: &RsMap<SubclassOf, Option<UObj>>,
        #[out] class_id: &mut u64,
        #[out] object_id: &mut u64,
        reject_return: bool,
    ) -> String {
        if reject_return {
            return "bad\0return".to_owned();
        }
        if let Some((key, value)) = values.iter().next() {
            *class_id = key.id();
            match value {
                Some(object) => {
                    *object_id = object.id();
                    if object.id() == 0 {
                        "null".to_owned()
                    } else {
                        "live".to_owned()
                    }
                }
                None => {
                    *object_id = u64::MAX;
                    "unset".to_owned()
                }
            }
        } else {
            *class_id = 0;
            *object_id = u64::MAX;
            "empty".to_owned()
        }
    }

    fn read_point_row(&self, table: UObj) -> f32 {
        DataTable::from_object(table.object())
            .row::<FTestRustPoint>("Row")
            .map(|point| point.x + point.y)
            .unwrap_or(-1.0)
    }

    fn probe_generated_reference_direction_delegate(
        owner_id: u64,
        listener_id: u64,
        multicast_owner_id: u64,
        sparse_owner_id: u64,
        object_id: u64,
        class_id: u64,
        interface_id: u64,
        replacement_object_id: u64,
        replacement_class_id: u64,
        replacement_interface_id: u64,
        case_index: i32,
    ) -> bool {
        let _ = (
            replacement_object_id,
            replacement_class_id,
            replacement_interface_id,
        );
        let listener = URsDelegateTestListener::from_object(ObjectPtr::from_id(listener_id));
        let object = AActor::from_object(ObjectPtr::from_id(object_id));
        let class = SubclassOf::<AActor>::from_id(class_id);
        let interface =
            URsReferenceDelegateInterface::from_object(ObjectPtr::from_id(interface_id));
        match case_index {
            0 => {
                let owner =
                    URsReferenceDelegateTestOwner::from_object(ObjectPtr::from_id(owner_id));
                owner.bind_const_ref_query(listener.raw(), "OnReferencesConstRef")
                    && owner.execute_const_ref_query(object, class, interface)
            }
            1 => {
                let owner =
                    URsReferenceDelegateTestOwner::from_object(ObjectPtr::from_id(owner_id));
                owner.bind_in_out_query(listener.raw(), "OnReferencesInOut");
                let mut object = object;
                let mut class = class;
                let mut interface = interface;
                owner
                    .execute_in_out_query(&mut object, &mut class, &mut interface)
                    .is_some()
            }
            2 => {
                let owner =
                    URsReferenceDelegateTestOwner::from_object(ObjectPtr::from_id(owner_id));
                owner.bind_out_query(listener.raw(), "OnReferencesOut");
                let mut object = object;
                let mut class = class;
                let mut interface = interface;
                owner
                    .execute_out_query(&mut object, &mut class, &mut interface)
                    .is_some()
            }
            3 => {
                let owner = URsReferenceMulticastTestOwner::from_object(ObjectPtr::from_id(
                    multicast_owner_id,
                ));
                owner.bind_in_value_notify(listener.raw(), "OnMulticastReferences")
                    && owner.broadcast_in_value_notify(object, class, interface)
            }
            4 => {
                let owner = URsReferenceMulticastTestOwner::from_object(ObjectPtr::from_id(
                    multicast_owner_id,
                ));
                owner.bind_const_ref_notify(listener.raw(), "OnMulticastConstRefReferences")
                    && owner.broadcast_const_ref_notify(object, class, interface)
            }
            5 => {
                let owner =
                    URsReferenceSparseTestOwner::from_object(ObjectPtr::from_id(sparse_owner_id));
                owner.bind_sparse_reference_notify(listener.raw(), "OnSparseReferences")
                    && owner.broadcast_sparse_reference_notify(object, class, interface)
            }
            6 => {
                let owner =
                    URsReferenceSparseTestOwner::from_object(ObjectPtr::from_id(sparse_owner_id));
                owner.bind_sparse_reference_const_ref_notify(
                    listener.raw(),
                    "OnSparseConstRefReferences",
                ) && owner.broadcast_sparse_reference_const_ref_notify(object, class, interface)
            }
            7 => {
                rureal::log_error("delegate: slot mismatch or unavailable codec for InOutQuery");
                true
            }
            8 => {
                rureal::log_error("delegate: slot mismatch or unavailable codec for OutQuery");
                true
            }
            9 => {
                rureal::log_error("delegate: direction mismatch for InValueNotify");
                rureal::log_error(
                    "delegate: rejected signature layout or buffer for InValueNotify",
                );
                true
            }
            10 => {
                rureal::log_error("delegate: direction mismatch for SparseReferenceNotify");
                rureal::log_error(
                    "delegate: rejected signature layout or buffer for SparseReferenceNotify",
                );
                true
            }
            _ => false,
        }
    }

    fn probe_generated_reference_delegate(
        owner_id: u64,
        listener_id: u64,
        object_id: u64,
        class_id: u64,
        interface_id: u64,
        case_index: i32,
    ) -> bool {
        let owner = URsReferenceDelegateTestOwner::from_object(ObjectPtr::from_id(owner_id));
        let listener = URsDelegateTestListener::from_object(ObjectPtr::from_id(listener_id));
        let object = AActor::from_object(ObjectPtr::from_id(object_id));
        let class = SubclassOf::<AActor>::from_id(class_id);
        let interface =
            URsReferenceDelegateInterface::from_object(ObjectPtr::from_id(interface_id));
        match case_index {
            0 => {
                owner.bind_reference_query(listener.raw(), "OnReferences")
                    && owner.execute_reference_query(object, class, interface)
            }
            4 => {
                owner.unbind_reference_query();
                !owner.execute_reference_query(object, class, interface)
            }
            6 => true,
            _ => false,
        }
    }

    fn probe_generated_map_delegate(owner_id: u64, listener_id: u64, case_index: i32) -> bool {
        let map_slot =
            SlotType::Container((SCRIPT_TYPE_MAP, SCRIPT_TYPE_INT32, SCRIPT_TYPE_STRING));
        let names = ["Input", "InOutEntries", "OutEntries"];
        let directions = [3, 2, 1];
        let slots = [Some(map_slot), Some(map_slot), Some(map_slot)];
        let signature = CheckedSignature::new(&names, &directions, &slots, Some(map_slot));
        match case_index {
            0 | 1 => {
                if !delegate::add(owner_id, "MapQuery", listener_id, "QueryMaps") {
                    return false;
                }
                let entries: &[(i32, &str)] = if case_index == 0 {
                    &[]
                } else {
                    &[(7, "first"), (8, "second")]
                };
                delegate::execute_checked(owner_id, "MapQuery", &signature, &[], |mut call| {
                    for (key, value) in entries {
                        let key = ScriptValue::number_bits(SCRIPT_TYPE_INT32, *key as i64 as u64);
                        let text = CString::new(*value).ok()?;
                        let value = ScriptValue::string(SCRIPT_TYPE_STRING, text.as_ptr());
                        // SAFETY: payloads are locals valid until dispatch returns.
                        if !unsafe { call.add_param_map_value(0, &key, &value) } {
                            return None;
                        }
                    }
                    Some(())
                })
                .is_some()
            }
            2 => {
                rureal::log_error(
                    "delegate: return slot mismatch or unavailable codec for MapQuery",
                );
                true
            }
            3 => {
                delegate::remove(owner_id, "MapQuery", 0, "");
                delegate::execute_checked(owner_id, "MapQuery", &signature, &[], |_| Some(()))
                    .is_none()
            }
            _ => false,
        }
    }

    fn probe_generated_array_set_delegate(
        owner_id: u64,
        listener_id: u64,
        case_index: i32,
    ) -> bool {
        let _ = owner_id;
        let listener = URsDelegateTestListener::from_object(ObjectPtr::from_id(listener_id));
        match case_index {
            0 => {
                if !listener.bind_container_query(listener.raw(), "QueryContainers") {
                    return false;
                }
                let input = RsArray::new();
                let mut tags = RsSet::new();
                tags.insert(7);
                let mut labels = RsArray::new();
                let Some(result) = listener.execute_container_query(&input, &mut tags, &mut labels)
                else {
                    return false;
                };
                result.is_empty() && tags.contains(&0) && tags.contains(&7) && labels.is_empty()
            }
            1 => {
                let input: RsArray<String> =
                    ["first", "second"].into_iter().map(str::to_owned).collect();
                let mut tags = RsSet::new();
                tags.insert(7);
                let mut labels = RsArray::new();
                let Some(result) = listener.execute_container_query(&input, &mut tags, &mut labels)
                else {
                    return false;
                };
                result == input && tags.contains(&2) && labels == input
            }
            2 => {
                rureal::log_error(
                    "delegate: return slot mismatch or unavailable codec for ContainerQuery",
                );
                true
            }
            3 => {
                listener.unbind_container_query();
                let input = RsArray::new();
                let mut tags = RsSet::new();
                let mut labels = RsArray::new();
                listener
                    .execute_container_query(&input, &mut tags, &mut labels)
                    .is_none()
            }
            _ => false,
        }
    }
}

#[uapi]
impl ITestRustProbe for ATestRustActor {
    fn probe_value(&self, value: i32) -> i32 {
        self.counter + value
    }
}

#[uclass(base = "/Script/CoreUObject.Object")]
#[derive(Default)]
struct UEnumPropertyFixture {
    #[uproperty]
    items: RsArray<ETestRustColor>,
    #[uproperty]
    by_color: RsMap<ETestRustColor, i32>,
    #[uproperty]
    colors_by_id: RsMap<i32, ETestRustColor>,
    #[uproperty]
    colors: RsSet<ETestRustColor>,
    #[uproperty]
    optional_color: Option<ETestRustColor>,
    #[uproperty(struct_path = "/Script/RurealGenerated.FEnumFields")]
    fields: FEnumFields,
    #[uproperty(struct_path = "/Script/RurealGenerated.FEnumFields")]
    optional_fields: Option<FEnumFields>,
}

#[ufunction]
impl UEnumPropertyFixture {
    fn read_enum_properties(&mut self) -> i32 {
        enum_body_count();
        if self.optional_fields.is_some() {
            2
        } else if !self.items.is_empty()
            || !self.by_color.is_empty()
            || !self.colors_by_id.is_empty()
            || !self.colors.is_empty()
            || self.optional_color.is_some()
            || !self.fields.values.is_empty()
        {
            1
        } else {
            0
        }
    }

    fn enum_property_body_calls() -> u32 {
        ENUM_BODY_COUNT.load(core::sync::atomic::Ordering::Relaxed)
    }
}

#[uclass(base = "/Script/Rureal.RurealAsyncActionBase")]
#[derive(Default)]
struct UTestRustAsyncCounter {}

#[ufunction]
impl UTestRustAsyncCounter {
    #[ufunction(returns = "/Script/Rureal.RurealAsyncActionBase")]
    fn create() -> UObj {
        UObj::from_id(0)
    }
}


#[uclass(
    base = "/Script/Engine.Character",
    override_components = { Mesh: "/Script/Engine.SkeletalMeshComponent" }
)]
#[derive(Default)]
struct ATestRustComponentOverride {}

#[uclass(base = "/Script/Engine.Character")]
#[derive(Default)]
struct ATestRustNativeEventProbe {
    #[uproperty]
    jump_count: i32,
}

#[ufunction]
impl ATestRustNativeEventProbe {
    #[ufunction(event)]
    fn on_jumped(&mut self) {
        self.jump_count += 1;
    }
}
