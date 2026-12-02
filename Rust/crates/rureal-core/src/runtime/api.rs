//! 以 Rust trait 实现形式表达的引擎接口。
//!
//! `#[uapi] impl IActor for MyActor` 会把已实现的方法导出为对应的 Blueprint
//! 事件。未实现的方法保持引擎默认行为，与 Blueprint 的 `Super` 语义一致。

use crate::object::UObj;

/// 接口 trait 中对象参数的标记类型。
///
/// 为项目生成的引擎绑定会用具体的类包装替换这些标记；运行时仅需要类型身份。
pub mod marker {
    /// `UObject` 标记。
    pub struct UObject;
    /// Actor 标记。
    pub struct AActor;
    /// 组件标记。
    pub struct UActorComponent;
    /// 场景组件标记。
    pub struct USceneComponent;
    /// 游戏实例标记。
    pub struct UGameInstance;
    /// 本地玩家标记。
    pub struct ULocalPlayer;
    /// 玩家控制器标记。
    pub struct APlayerController;
    /// 世界标记。
    pub struct UWorld;
    /// 数据表标记。
    pub struct UDataTable;
    /// 资产管理器标记。
    pub struct UAssetManager;
    /// 输入组件标记。
    pub struct UInputComponent;
    /// 增强输入组件标记。
    pub struct UEnhancedInputComponent;
    /// 增强输入动作标记。
    pub struct UInputAction;
    /// 引擎子系统标记。
    pub struct UEngineSubsystem;
    /// GameInstance 子系统标记。
    pub struct UGameInstanceSubsystem;
    /// 本地玩家子系统标记。
    pub struct ULocalPlayerSubsystem;
    /// 世界子系统标记。
    pub struct UWorldSubsystem;
    /// 主数据资产标记。
    pub struct UPrimaryDataAsset;
    /// 开发者设置标记。
    pub struct UDeveloperSettings;
    /// CheatManager 标记。
    pub struct ACheatManager;
    /// 复制对象标记。
    pub struct UReplicatedObject;
    /// Blueprint 异步动作标记。
    pub struct UBlueprintAsyncActionBase;
    /// 可取消异步动作标记。
    pub struct UCancellableAsyncAction;
}

/// Actor 事件集合。
pub trait IActor {
    /// 在 Actor 开始游戏时调用（Blueprint `ReceiveBeginPlay`）。
    fn begin_play(&mut self) {}

    /// 在 Actor 结束游戏时调用（Blueprint `ReceiveEndPlay`）。
    fn end_play(&mut self) {}

    /// 在 tick 期间每帧调用（Blueprint `ReceiveTick`）。
    fn tick(&mut self, delta_seconds: f32) {
        let _ = delta_seconds;
    }

    /// 当另一个 Actor 开始与本 Actor 重叠时调用。
    fn notify_actor_begin_overlap(&mut self, other_actor: UObj<marker::AActor>) {
        let _ = other_actor;
    }

    /// 当另一个 Actor 结束与本 Actor 的重叠时调用。
    fn notify_actor_end_overlap(&mut self, other_actor: UObj<marker::AActor>) {
        let _ = other_actor;
    }

    /// 在 Actor 被销毁之前调用。
    fn notify_actor_destroyed(&mut self) {}
}

/// 最小对象事件集合。
pub trait IObject {
    /// 在对象开始游戏时调用（Blueprint `ReceiveBeginPlay`）。
    fn begin_play(&mut self) {}
}

/// 引擎子系统生命周期。
pub trait IEngineSubsystem {
    /// 子系统初始化后调用。
    fn initialize(&mut self) {}

    /// 子系统释放前调用。
    fn deinitialize(&mut self) {}

    /// 每帧调用。
    fn tick(&mut self, delta_seconds: f32) {
        let _ = delta_seconds;
    }
}

/// GameInstance 子系统生命周期。
pub trait IGameInstanceSubsystem {
    /// 子系统初始化后调用。
    fn initialize(&mut self) {}

    /// 子系统释放前调用。
    fn deinitialize(&mut self) {}

    /// 每帧调用。
    fn tick(&mut self, delta_seconds: f32) {
        let _ = delta_seconds;
    }
}

/// 本地玩家子系统生命周期。
pub trait ILocalPlayerSubsystem {
    /// 子系统初始化后调用。
    fn initialize(&mut self) {}

    /// 子系统释放前调用。
    fn deinitialize(&mut self) {}

    /// 每帧调用。
    fn tick(&mut self, delta_seconds: f32) {
        let _ = delta_seconds;
    }

    /// 关联的玩家控制器变化时调用。
    fn player_controller_changed(&mut self, controller: UObj<marker::APlayerController>) {
        let _ = controller;
    }
}

/// 世界子系统生命周期。
pub trait IWorldSubsystem {
    /// 子系统初始化后调用。
    fn initialize(&mut self) {}

    /// 子系统释放前调用。
    fn deinitialize(&mut self) {}

    /// 每帧调用。
    fn tick(&mut self, delta_seconds: f32) {
        let _ = delta_seconds;
    }

    /// 世界开始播放时调用。
    fn world_begin_play(&mut self) {}

    /// 世界组件更新时调用。
    fn world_components_updated(&mut self) {}
}

/// Blueprint 异步动作生命周期。
pub trait IAsyncAction {
    /// 动作开始执行时调用。
    fn activate(&mut self) {}

    /// 动作被取消时调用；不可取消动作忽略该事件。
    fn cancel(&mut self) {}
}

/// 编辑器子系统生命周期。
pub trait IEditorSubsystem {
    /// 是否创建该编辑器子系统。
    fn should_create_subsystem(&mut self, outer: UObj<marker::UObject>) -> bool {
        let _ = outer;
        true
    }

    /// 子系统初始化后调用。
    fn initialize(&mut self) {}

    /// 子系统释放前调用。
    fn deinitialize(&mut self) {}
}
