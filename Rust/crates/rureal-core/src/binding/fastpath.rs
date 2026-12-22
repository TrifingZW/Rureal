//! 显式、可选的 Actor 值读取；不参与生成函数的选择。
//!
//! 新代码使用 [`read_actor`] 并保留对象 ID 的序列号。默认只走宿主的通用原生实例帧。
//! 只有缺少直绑或宿主明确报告**尚未派发**时才允许等价回退；失败、代际变化和未知
//! 返回码一律终止。反射入口也必须具备同一套签名和接收者检查，不能退回裸指针 ABI。
//!
//! 任何性能调整都不得移除下列检查：游戏线程/关闭门、非零反射代际、带序列号的
//! 有效对象 ID、宿主对象解析、完整函数/槽签名、调用前后代际复核。回退只能走向
//! 同一语义的受检反射入口，不能在失败后重试或改走未检查的本地调用。

use core::cell::Cell;
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

use crate::binding::binds::keyed::Bind_URurealFastPath as ffi;
use crate::binding::engine::{ObjectPtr, reflection_generation};

type Reader = ffi::GetActorLocationFn;

/// 闭集：仅允许 AActor 声明的零入参、单值返回、非事件、非 RPC 的 const 读取。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ActorGetter {
    /// `K2_GetActorLocation`，返回 `(x, y, z)`。
    Location,
    /// `K2_GetActorRotation`，返回 `(pitch, yaw, roll)`，单位为度。
    Rotation,
    /// `GetActorScale3D`，返回 `(x, y, z)`。
    Scale3D,
    /// `GetVelocity`，子类的虚派发保留给通用帧。
    Velocity,
}

/// 逐次选择；不会改变其他线程、调用或模块的策略。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Mode {
    /// 不解析、不尝试直绑。
    #[default]
    Reflected,
    /// 显式尝试直绑，不具备能力时允许同语义回退。
    PreferDirect,
    /// 只允许直绑；可用于排除未命中样本。
    DirectOnly,
}

/// 本次读取实际走的路径，而非请求的策略。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Route {
    Direct,
    Reflected,
    /// 未提供确切版本的直绑键。
    FallbackMissing,
    /// 接收者不适用直绑，宿主保证未调用目标。
    FallbackInapplicable,
}

impl Route {
    /// 只有该路由计为直绑命中；回退到反射不算快路。
    #[must_use]
    pub const fn is_direct(self) -> bool {
        matches!(self, Self::Direct)
    }

    /// 通用受检反射入口，包括显式选择与派发前回退。
    #[must_use]
    pub const fn is_reflected(self) -> bool {
        matches!(self, Self::Reflected | Self::FallbackMissing | Self::FallbackInapplicable)
    }

    /// 只有直绑在未派发前不可用时才允许回退；失败和代际变化不属于回退。
    #[must_use]
    pub const fn is_fallback(self) -> bool {
        matches!(self, Self::FallbackMissing | Self::FallbackInapplicable)
    }
}

/// 成功读取的值与来源；不以默认值表示失败。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Read<T> {
    pub value: T,
    pub route: Route,
}

impl<T> Read<T> {
    /// 在不丢失路径证据的情况下转换为引擎值类型。
    pub fn map<U>(self, convert: impl FnOnce(T) -> U) -> Read<U> {
        Read {
            value: convert(self.value),
            route: self.route,
        }
    }
}

/// `Rejected` 也可能发生在宿主已执行目标、但不能安全发布结果之后，禁止重试。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReadError {
    /// 宿主未就绪、已关闭、非游戏线程或不存在有效反射代际。
    Unavailable,
    /// 空 ID、旧式无序列号 ID 或无效索引编码。
    InvalidId,
    /// 解析或调用期间代际发生变化；丢弃暂存值。
    StaleGeneration,
    MissingBinding(Route),
    Inapplicable,
    Rejected(Route),
}

/// 当前 Rust 模块内的累积计数；不清零，比较同一负载前后的差值。
/// `hits + misses` 是通过入口预检后的直绑请求数，包含宿主计数看不到的缺键；
/// `reflected`、`fallbacks` 只计成功，二者互斥。各字段独立采样。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Stats {
    pub hits: u64,
    pub misses: u64,
    pub reflected: u64,
    pub fallbacks: u64,
}

impl Stats {
    /// 同一模块内两个快照的差。计数器不回绕也不清零；`misses` 在直绑未提交时也累加。
    /// 基准必须在计时区间外取快照，不能把命中数换算成耗时。
    #[must_use]
    pub const fn saturating_since(self, earlier: Self) -> Self {
        Self {
            hits: self.hits.saturating_sub(earlier.hits),
            misses: self.misses.saturating_sub(earlier.misses),
            reflected: self.reflected.saturating_sub(earlier.reflected),
            fallbacks: self.fallbacks.saturating_sub(earlier.fallbacks),
        }
    }
}

static HITS: AtomicU64 = AtomicU64::new(0);
static MISSES: AtomicU64 = AtomicU64::new(0);
static REFLECTED: AtomicU64 = AtomicU64::new(0);
static FALLBACKS: AtomicU64 = AtomicU64::new(0);

/// 读取当前模块统计；单次判断优先使用 [`Read::route`]。
#[must_use]
pub fn stats() -> Stats {
    Stats {
        hits: HITS.load(Relaxed),
        misses: MISSES.load(Relaxed),
        reflected: REFLECTED.load(Relaxed),
        fallbacks: FALLBACKS.load(Relaxed),
    }
}

fn generation() -> Option<u64> {
    if crate::shutdown_requested() {
        return None;
    }
    // 宿主只允许在游戏线程读取代际；先过此门，再解析任何快路键。
    reflection_generation().filter(|&value| value != 0)
}

impl ActorGetter {
    fn resolve(self, direct: bool, expected: u64) -> Option<Reader> {
        // 每个具名键独占缓存；不持锁跨越宿主查找，不永久缓存缺失，也不缓存 UObject。
        macro_rules! reader {
            ($key:ident) => {{
                thread_local! {
                    static CACHE: Cell<Option<(u64, Reader)>> = const { Cell::new(None) };
                }
                if let Some((stamp, function)) = CACHE.get()
                    && stamp == expected
                {
                    return Some(function);
                }
                let function = ffi::$key.resolve_optional()?;
                CACHE.set(Some((expected, function)));
                Some(function)
            }};
        }
        match (self, direct) {
            (Self::Location, true) => reader!(GetActorLocation),
            (Self::Rotation, true) => reader!(GetActorRotation),
            (Self::Scale3D, true) => reader!(GetActorScale3D),
            (Self::Velocity, true) => reader!(GetVelocity),
            (Self::Location, false) => reader!(ReflectActorLocation),
            (Self::Rotation, false) => reader!(ReflectActorRotation),
            (Self::Scale3D, false) => reader!(ReflectActorScale3D),
            (Self::Velocity, false) => reader!(ReflectVelocity),
        }
    }
}

fn read_with(
    id: u64,
    expected: u64,
    mode: Mode,
    mut resolve: impl FnMut(bool) -> Option<Reader>,
) -> Result<Read<(f64, f64, f64)>, ReadError> {
    if id >> 32 == 0 || id as i32 <= 0 {
        return Err(ReadError::InvalidId);
    }
    let mut invoke = |route: Route| {
        if generation() != Some(expected) {
            return Err(ReadError::StaleGeneration);
        }
        let reader = resolve(route == Route::Direct);
        if generation() != Some(expected) {
            return Err(ReadError::StaleGeneration);
        }
        let reader = reader.ok_or(ReadError::MissingBinding(route))?;
        let (mut x, mut y, mut z) = (0.0, 0.0, 0.0);
        // SAFETY: 只解析共享表中对应的 c64 签名。宿主校验 ID、代际与完整反射签名；
        // 三个可写、互不别名的本地变量活到同步调用结束，宿主不保留其地址。
        let status = unsafe { reader(id, expected, &mut x, &mut y, &mut z) };
        if generation() != Some(expected) {
            return Err(ReadError::StaleGeneration);
        }
        match status {
            1 => Ok(Read {
                value: (x, y, z),
                route,
            }),
            0 if route == Route::Direct => Err(ReadError::Inapplicable),
            _ => Err(ReadError::Rejected(route)),
        }
    };

    if mode == Mode::Reflected {
        let value = invoke(Route::Reflected)?;
        REFLECTED.fetch_add(1, Relaxed);
        return Ok(value);
    }
    let miss = match invoke(Route::Direct) {
        Ok(value) => {
            HITS.fetch_add(1, Relaxed);
            return Ok(value);
        }
        Err(error) => error,
    };
    MISSES.fetch_add(1, Relaxed);
    let route = match (mode, miss) {
        (Mode::PreferDirect, ReadError::MissingBinding(Route::Direct)) => Route::FallbackMissing,
        (Mode::PreferDirect, ReadError::Inapplicable) => Route::FallbackInapplicable,
        _ => return Err(miss),
    };
    let value = invoke(route)?;
    FALLBACKS.fetch_add(1, Relaxed);
    Ok(value)
}

/// 按带序列号的宿主对象 ID 读取（例如 `actor.id()`）；不需要先还原裸指针。
/// 返回三个 double，顺序见 [`ActorGetter`]。两条路径都不支持模板、过期或非 Actor 对象。
pub fn read_actor(
    id: u64,
    getter: ActorGetter,
    mode: Mode,
) -> Result<Read<(f64, f64, f64)>, ReadError> {
    let expected = generation().ok_or(ReadError::Unavailable)?;
    read_with(id, expected, mode, |direct| getter.resolve(direct, expected))
}

// 旧入口仅按当前地址匹配；ObjectPtr 不携带序列号，无法识别调用前已复用的地址。
// 不得调用 object.id()/is_valid()：安全 Rust 可以用任意地址构造 ObjectPtr。
fn direct(object: ObjectPtr, getter: ActorGetter) -> Option<(f64, f64, f64)> {
    if object.is_null() {
        return None;
    }
    let expected = generation()?;
    let identify = ffi::ActorIdForAddress.resolve_optional()?;
    if generation() != Some(expected) {
        return None;
    }
    // SAFETY: 此键只比较地址，不解引用传入值，也不保留该地址。
    let id = unsafe { identify(object.raw_ptr().cast_const(), expected) };
    read_with(id, expected, Mode::DirectOnly, |direct| getter.resolve(direct, expected))
        .ok()
        .map(|read| read.value)
}

/// 显式直读当前位置。兼容入口按地址枚举存活 Actor，不能检测此前的地址复用；
/// 高频或跨帧调用请使用持有原始对象 ID 的 [`read_actor`]。
pub fn actor_location(object: ObjectPtr) -> Option<(f64, f64, f64)> {
    direct(object, ActorGetter::Location)
}

/// 显式直读 `(pitch, yaw, roll)`；地址与生命周期限制同 [`actor_location`]。
pub fn actor_rotation(object: ObjectPtr) -> Option<(f64, f64, f64)> {
    direct(object, ActorGetter::Rotation)
}

/// 显式直读缩放；地址与生命周期限制同 [`actor_location`]。
pub fn actor_scale3d(object: ObjectPtr) -> Option<(f64, f64, f64)> {
    direct(object, ActorGetter::Scale3D)
}

/// 显式直读速度；子类不适用时返回 `None`，可用 [`read_actor`] 显式允许回退。
pub fn actor_velocity(object: ObjectPtr) -> Option<(f64, f64, f64)> {
    direct(object, ActorGetter::Velocity)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::binding::binds::{ReflectionBinds, delegate_test_support::with_reflection};
    use std::sync::LazyLock;

    const ID: u64 = (19 << 32) | 7;
    const STAMP: u64 = 41;
    const VALUE: (f64, f64, f64) = (23.5, -7.25, 81.125);

    thread_local! {
        static STAMP_NOW: Cell<u64> = const { Cell::new(STAMP) };
    }

    unsafe extern "C" fn game_thread() -> bool {
        true
    }

    unsafe extern "C" fn current() -> u64 {
        STAMP_NOW.get()
    }

    static HOST: LazyLock<ReflectionBinds> = LazyLock::new(|| {
        let mut reflection = ReflectionBinds::unused_for_test();
        reflection.is_game_thread = game_thread;
        reflection.get_reflection_generation = current;
        reflection
    });

    unsafe extern "C" fn success(
        id: u64,
        stamp: u64,
        x: *mut f64,
        y: *mut f64,
        z: *mut f64,
    ) -> i32 {
        if (id, stamp) != (ID, STAMP) {
            return -1;
        }
        // SAFETY: read_with passes three live, distinct local outputs.
        unsafe { (*x, *y, *z) = VALUE };
        1
    }

    unsafe extern "C" fn status<const CODE: i32>(
        _: u64,
        _: u64,
        _: *mut f64,
        _: *mut f64,
        _: *mut f64,
    ) -> i32 {
        CODE
    }

    unsafe extern "C" fn invalidate(_: u64, _: u64, _: *mut f64, _: *mut f64, _: *mut f64) -> i32 {
        STAMP_NOW.set(STAMP + 1);
        1
    }

    unsafe extern "C" fn write_then_fail(
        _: u64,
        _: u64,
        x: *mut f64,
        y: *mut f64,
        z: *mut f64,
    ) -> i32 {
        // SAFETY: read_with passes three live, distinct local outputs.
        unsafe { (*x, *y, *z) = VALUE };
        -1
    }

    #[test]
    fn route_and_stats_helpers_keep_fast_path_and_reflection_separate() {
        assert_eq!(Mode::default(), Mode::Reflected);
        let routes: [(Route, bool, bool, bool); 4] = [
            (Route::Direct, true, false, false),
            (Route::Reflected, false, true, false),
            (Route::FallbackMissing, false, true, true),
            (Route::FallbackInapplicable, false, true, true),
        ];
        for (route, direct, reflected, fallback) in routes {
            assert_eq!(route.is_direct(), direct, "{route:?}");
            assert_eq!(route.is_reflected(), reflected, "{route:?}");
            assert_eq!(route.is_fallback(), fallback, "{route:?}");
            // 四个变体恰好分成直绑与通用反射两类，回退只属于后者。
            assert!(route.is_direct() != route.is_reflected(), "{route:?}");
            assert!(
                !route.is_fallback() || (route.is_reflected() && !route.is_direct()),
                "{route:?}"
            );
        }

        let earlier = Stats {
            hits: 5,
            misses: 7,
            reflected: 11,
            fallbacks: 2,
        };
        let later = Stats {
            hits: 8,
            misses: 7,
            reflected: 13,
            fallbacks: 3,
        };
        assert_eq!(
            later.saturating_since(earlier),
            Stats {
                hits: 3,
                misses: 0,
                reflected: 2,
                fallbacks: 1,
            }
        );
        // 反向取差不得回转，任何字段都不能进入 u64 回绕。
        assert_eq!(earlier.saturating_since(later), Stats::default());
    }

    #[test]
    fn wrong_thread_and_zero_generation_never_resolve_a_reader() {
        unsafe extern "C" fn worker() -> bool {
            false
        }
        static WORKER: LazyLock<ReflectionBinds> = LazyLock::new(|| {
            let mut reflection = ReflectionBinds::unused_for_test();
            reflection.is_game_thread = worker;
            reflection
        });
        for mode in [Mode::Reflected, Mode::PreferDirect, Mode::DirectOnly] {
            with_reflection(&WORKER, || {
                assert_eq!(
                    read_actor(ID, ActorGetter::Location, mode),
                    Err(ReadError::Unavailable)
                );
            });
            with_reflection(&HOST, || {
                STAMP_NOW.set(0);
                assert_eq!(
                    read_actor(ID, ActorGetter::Location, mode),
                    Err(ReadError::Unavailable)
                );
                STAMP_NOW.set(STAMP);
            });
        }
    }

    #[test]
    fn one_fixture_distinguishes_disabled_hit_and_both_pre_dispatch_misses() {
        with_reflection(&HOST, || {
            STAMP_NOW.set(STAMP);
            let cases: [(Mode, Option<Reader>, Route, &[bool]); 5] = [
                (Mode::default(), Some(success), Route::Reflected, &[false]),
                (Mode::PreferDirect, Some(success), Route::Direct, &[true]),
                (Mode::DirectOnly, Some(success), Route::Direct, &[true]),
                (Mode::PreferDirect, None, Route::FallbackMissing, &[true, false]),
                (
                    Mode::PreferDirect,
                    Some(status::<0>),
                    Route::FallbackInapplicable,
                    &[true, false],
                ),
            ];
            for (mode, direct, route, lookups) in cases {
                let mut seen = Vec::new();
                let result = read_with(ID, STAMP, mode, |fast| {
                    seen.push(fast);
                    if fast {
                        direct
                    } else {
                        Some(success)
                    }
                });
                assert_eq!(
                    result,
                    Ok(Read {
                        value: VALUE,
                        route
                    })
                );
                assert_eq!(seen, lookups);
            }
        });
    }

    #[test]
    fn fastpath_workload_separates_reflected_direct_and_fallback_routes() {
        with_reflection(&HOST, || {
            const READS: usize = 32;
            STAMP_NOW.set(STAMP);
            for _ in 0..READS {
                let read = read_with(ID, STAMP, Mode::Reflected, |direct| {
                    assert!(!direct, "Reflected must not resolve a direct key");
                    Some(success)
                })
                .expect("reflected workload succeeds");
                assert_eq!(read.route, Route::Reflected);
            }
            for _ in 0..READS {
                let read = read_with(ID, STAMP, Mode::PreferDirect, |direct| {
                    assert!(direct, "PreferDirect must try the direct key first");
                    Some(success)
                })
                .expect("direct workload succeeds");
                assert_eq!(read.route, Route::Direct);
            }
            for _ in 0..READS {
                let mut resolutions = 0;
                let read = read_with(ID, STAMP, Mode::PreferDirect, |direct| {
                    resolutions += 1;
                    if direct {
                        None
                    } else {
                        Some(success)
                    }
                })
                .expect("fallback workload succeeds");
                // 一次直绑缺键后只走同一语义的反射入口，不回重试直绑。
                assert_eq!((read.route, resolutions), (Route::FallbackMissing, 2));
                assert!(read.route.is_reflected() && !read.route.is_direct());
            }
        });
    }

    #[test]
    fn no_retry_or_publication_after_failure_or_invalidation() {
        with_reflection(&HOST, || {
            let cases: [(Reader, ReadError); 3] = [
                (status::<-1>, ReadError::Rejected(Route::Direct)),
                (status::<2>, ReadError::Rejected(Route::Direct)),
                (invalidate, ReadError::StaleGeneration),
            ];
            for (reader, error) in cases {
                STAMP_NOW.set(STAMP);
                let result = read_with(ID, STAMP, Mode::PreferDirect, |fast| {
                    assert!(fast, "terminal direct failures must not use a second route");
                    Some(reader)
                });
                assert_eq!(result, Err(error));
            }
            STAMP_NOW.set(STAMP);
            assert_eq!(
                read_with(ID, STAMP, Mode::PreferDirect, |_| {
                    STAMP_NOW.set(STAMP + 1);
                    None
                }),
                Err(ReadError::StaleGeneration)
            );
            STAMP_NOW.set(STAMP);
            assert_eq!(
                read_with(ID, STAMP, Mode::PreferDirect, |fast| {
                    if fast {
                        Some(status::<0>)
                    } else {
                        Some(invalidate)
                    }
                }),
                Err(ReadError::StaleGeneration)
            );
            STAMP_NOW.set(STAMP);
            assert_eq!(
                read_with(ID, STAMP, Mode::DirectOnly, |fast| {
                    assert!(fast);
                    None
                }),
                Err(ReadError::MissingBinding(Route::Direct))
            );
            // DirectOnly also rejects an inapplicable receiver instead of using the reflected path.
            assert_eq!(
                read_with(ID, STAMP, Mode::DirectOnly, |fast| {
                    assert!(fast);
                    Some(status::<0>)
                }),
                Err(ReadError::Inapplicable)
            );
            assert_eq!(
                read_with(ID, STAMP, Mode::PreferDirect, |_| None),
                Err(ReadError::MissingBinding(Route::FallbackMissing))
            );
            assert_eq!(
                read_with(ID, STAMP, Mode::Reflected, |_| None),
                Err(ReadError::MissingBinding(Route::Reflected))
            );
            assert_eq!(
                read_with(ID, STAMP, Mode::Reflected, |_| Some(status::<0>)),
                Err(ReadError::Rejected(Route::Reflected))
            );
            // 宿主写入过输出也不构成提交；DirectOnly 同样不接受 -1。
            let mut resolutions = 0;
            assert_eq!(
                read_with(ID, STAMP, Mode::PreferDirect, |fast| {
                    resolutions += 1;
                    assert!(fast, "a terminal direct failure must not use a second route");
                    Some(write_then_fail)
                }),
                Err(ReadError::Rejected(Route::Direct))
            );
            assert_eq!(resolutions, 1);
            assert_eq!(
                read_with(ID, STAMP, Mode::DirectOnly, |fast| {
                    assert!(fast);
                    Some(status::<-1>)
                }),
                Err(ReadError::Rejected(Route::Direct))
            );
            let fallbacks: [(Reader, ReadError); 2] = [
                (status::<-1>, ReadError::Rejected(Route::FallbackMissing)),
                (status::<0>, ReadError::Rejected(Route::FallbackMissing)),
            ];
            for (fallback, error) in fallbacks {
                let mut resolutions = 0;
                assert_eq!(
                    read_with(ID, STAMP, Mode::PreferDirect, |fast| {
                        resolutions += 1;
                        if fast {
                            None
                        } else {
                            Some(fallback)
                        }
                    }),
                    Err(error)
                );
                assert_eq!(resolutions, 2, "fallback failure must not retry");
            }
            for mode in [Mode::Reflected, Mode::PreferDirect, Mode::DirectOnly] {
                for invalid in [0, 7, 1 << 32, u64::MAX] {
                    assert_eq!(
                        read_with(invalid, STAMP, mode, |_| panic!("invalid ID")),
                        Err(ReadError::InvalidId)
                    );
                }
            }
        });
    }
}
