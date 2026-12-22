//! Rureal 脚本门面。
//!
//! 脚本 crate 仅需依赖 `rureal`：该门面重新导出 ABI 类型
//! （`sys`）、运行时（`core`）以及属性宏。

pub use rureal_core as core;
pub use rureal_macros::{
    entry, uapi, uclass, udelegate, uenum, ufunction, uinterface, umodule, ustruct,
};
pub use rureal_sys as sys;

pub use rureal_core::engine;
pub use rureal_core::{
    AssetManager, AsyncClass, AsyncObject, AsyncPrimaryAsset, Base, CallBuffer, DataTable, Delay,
    EEndPlayReason, EInputEvent, ETriggerEvent, FFieldPath, FGuid, FInputEvent, FInstancedStruct,
    FIntPoint, FIntVector, FKey, FKeyEvent, FMargin, FMatrix, FMatrix44f, FName, FPrimaryAssetId,
    FPrimaryAssetType, FRandomStream, FSoftObjectPath, FText, FTopLevelAssetPath, FUtf8String,
    FVector2f, FVector3f, FVector4, FVector4f, FunctionLayout, GameStaticVar, GameplayTag,
    GameplayTagContainer, GameplayTagQuery, IActor, IAsyncAction, IEditorSubsystem,
    IEngineSubsystem, IGameInstanceSubsystem, ILocalPlayerSubsystem, IObject, IWorldSubsystem,
    InitContext, JoinHandle, LazyObjectPtr, ObjectPtr, RsArray, RsMap, RsSet, RurealError,
    RurealKey, RurealResult, ScriptEnum, ScriptError, ScriptErrorCode, ScriptErrorContext,
    ScriptResult, SoftClassPtr, SoftObjectPtr, StringTable, StrongObjectPtr, SubclassOf,
    TimerHandle, UClass, UFunction, UInterface, UObj, UObjView, WeakObjectPtr, WorldStaticVar,
    actor_bounds, actor_component_by_class, actor_component_by_name, actor_replicates,
    add_actor_replicated_sub_object, add_component_replicated_sub_object, async_load, async_task,
    bind_enhanced_action, bind_input_action, bind_input_axis, cancel_async_action,
    clear_world_static_vars, controller_local_player, create_user_widget, defer, delegate,
    editor_object, engine_object, engine_subsystem, error, executor, game_instance_subsystem,
    host_capabilities, host_has_capability, info, instance, is_actor_replicated_sub_object,
    is_async_action_active, is_component_replicated, is_component_replicated_sub_object,
    is_gameplay_tag_valid, is_pie_active, load_class, load_class_async, load_class_async_in_world,
    load_object, load_object_async, load_object_async_in_world, load_primary_asset,
    load_primary_asset_in_world, local_player_subsystem, log_error, log_info, log_warn,
    mark_actor_network_addressable, mark_object_as_garbage, matrix_from_rotator, module_shard,
    module_shutdown_shard, mount_point_exists, object_is_in_blueprint, object_is_template,
    object_outer, print_string, register_async_action, register_engine_self_test,
    register_gameplay_tag, register_mount_point, remove_actor_replicated_sub_object,
    remove_component_replicated_sub_object, remove_enhanced_binding, request_end_pie,
    resolve_soft_object, script, script_class_shard, script_delegate_impl_shard,
    script_delegate_shard, script_enum_shard, script_function_shard, script_interface_impl_shard,
    script_interface_shard, script_struct_shard, seamless_travel, server_travel,
    set_actor_replicates, set_async_ready_to_destroy, set_component_replicated, set_interval,
    set_timeout, set_widget_owning_controller, sleep, spawn, spawn_detached, timer,
    unregister_mount_point, warn, widget_owning_controller, widget_owning_local_player,
    world_game_instance, world_map_name, world_real_time_seconds, world_settings, world_subsystem,
    world_time_seconds, world_type, yield_now,
};

/// Rureal 脚本 crate 的常用导入。
pub mod prelude {
    pub use crate::core::InitContext;
    pub use crate::core::api::{
        IActor, IAsyncAction, IEditorSubsystem, IEngineSubsystem, IGameInstanceSubsystem,
        ILocalPlayerSubsystem, IObject, IWorldSubsystem, marker,
    };
    pub use crate::core::delegate::Value as DelegateValue;
    pub use crate::core::{
        AssetManager, AsyncClass, AsyncObject, AsyncPrimaryAsset, Base, DataTable, Delay,
        EEndPlayReason, EInputEvent, ETriggerEvent, FFieldPath, FGuid, FInputEvent,
        FInstancedStruct, FIntPoint, FIntVector, FKey, FKeyEvent, FMargin, FMatrix, FMatrix44f,
        FName, FPrimaryAssetId, FPrimaryAssetType, FRandomStream, FSoftObjectPath, FText,
        FTopLevelAssetPath, FUtf8String, FVector2f, FVector3f, FVector4, FVector4f, GameStaticVar,
        GameplayTag, GameplayTagContainer, GameplayTagQuery, InterfaceResult, JoinHandle,
        LazyObjectPtr, ObjectPtr, RsArray, RsMap, RsSet, RurealError, RurealKey, RurealResult,
        ScriptEnum, ScriptError, ScriptErrorCode, ScriptErrorContext, ScriptResult, SoftClassPtr,
        SoftObjectPtr, StringTable, StrongObjectPtr, SubclassOf, TimerHandle, UClass, UFunction,
        UInterface, UObj, UObjView, WeakObjectPtr, WorldStaticVar, actor_bounds,
        actor_component_by_class, actor_component_by_name, actor_replicates,
        add_actor_replicated_sub_object, add_component_replicated_sub_object, async_load,
        async_task, bind_enhanced_action, bind_input_action, bind_input_axis, cancel_async_action,
        clear_world_static_vars, controller_local_player, create_user_widget, defer, delegate,
        editor_object, engine_object, engine_subsystem, error, executor, game_instance_subsystem,
        host_capabilities, host_has_capability, info, instance, is_actor_replicated_sub_object,
        is_async_action_active, is_component_replicated, is_component_replicated_sub_object,
        is_gameplay_tag_valid, is_pie_active, load_class, load_class_async,
        load_class_async_in_world, load_object, load_object_async, load_object_async_in_world,
        load_primary_asset, load_primary_asset_in_world, local_player_subsystem, log_error,
        log_info, log_warn, mark_actor_network_addressable, mark_object_as_garbage,
        matrix_from_rotator, mount_point_exists, object_is_in_blueprint, object_is_template,
        object_outer, print_string, register_async_action, register_gameplay_tag,
        register_mount_point, remove_actor_replicated_sub_object,
        remove_component_replicated_sub_object, remove_enhanced_binding, request_end_pie,
        resolve_soft_object, seamless_travel, server_travel, set_actor_replicates,
        set_async_ready_to_destroy, set_component_replicated, set_interval, set_timeout,
        set_widget_owning_controller, sleep, spawn, spawn_detached, timer, unregister_mount_point,
        warn, widget_owning_controller, widget_owning_local_player, world_game_instance,
        world_map_name, world_real_time_seconds, world_settings, world_subsystem,
        world_time_seconds, world_type, yield_now,
    };
    pub use crate::{
        entry, uapi, uclass, udelegate, uenum, ufunction, uinterface, umodule, ustruct,
    };
}
