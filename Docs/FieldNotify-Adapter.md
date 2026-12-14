# Native FieldNotify adapter for script-exposed fields (M4-04)

`URsFieldNotifyAdapter` is a **separate native UObject**, not an implementation of
`INotifyFieldValueChanged` on a dynamically generated `URsClass`. Subscribe to the
adapter and read through its typed methods. Its one-field descriptor is per instance;
it does not add a reflected property to the adapter class or its CDO. It does not make
the target discoverable as a native FieldNotify/MVVM source.

## Evidence

`Saved/Logs/RurealUnifiedValidation.log` recorded the **previous**
`Rureal.Runtime.FieldNotifyAdapter` in the 144/144 Editor audit. That version covered
a Blueprint-visible script `int32`, actual subscription, read/write, unchanged writes,
explicit notification, handle/user removal and unbind, plus rejected null/missing/array
bindings. The log predates the changes below; it does not validate the expanded fixture,
the class policy, the additional types, accessor dispatch, reentry or packaged use.
**New source only; no new run or pass is claimed.**

## Host integration

- Keep the existing `EScriptPropertyFlags::FieldNotify` rejection in
  `FRurealRuntimeHost::CompileScriptClass`. Adding a native interface with a synthetic
  pointer offset is not a substitute for a C++ implementation.
- Include `Runtime/RsFieldNotifyAdapterBinding.h` in `RsScriptClasses.cpp`. After the
  interface loop and immediately **before** assigning `NewClass->ClassConstructor`,
  call the following on the unpublished class, while the descriptor is still borrowed:

  ```cpp
  FString AdapterError;
  if (!URsFieldNotifyAdapterBinding::Install(*NewClass, *Descriptor, AdapterError))
  {
      return Fail(*AdapterError);
  }
  ```

  This is a required integration step in the separately owned host file. It rejects
  an explicit native `INotifyFieldValueChanged` entry (including a derived interface),
  **not** a real native implementation inherited from an engine base. The adapter
  refuses a missing policy; omitting this call does not silently enable raw access.
  The current host source already performs this call in `RsScriptClasses.cpp` after
  the interface loop and before `ClassConstructor`; that is source state, not a new
  run result.
- `Source/Rureal/Private/Runtime/RsFieldNotifyAdapterBinding.{h,cpp}` stores copied
  `FName` routes on the declaring class via `DynamicBindingObjects`. No delegate is
  installed by that object. Rebuilding replaces only this policy; there is no global
  class map, borrowed descriptor memory or retained `FProperty*`. The route does not
  rely on `WITH_METADATA` and is installed again when the script class is reconstructed
  in a game. If Kismet rebuilds a consolidated event graph, `FRsCompilerContext` restores
  surviving host-owned transient bindings after CDO compilation without replacing a new
  binding of the same class. The private reflected types require the usual UHT build,
  not committed generated files.
- `Source/Rureal/Public/Runtime/RsFieldNotifyAdapter.h` and its private `.cpp` contain
  the public control surface and the actual native delegate boundary. `FieldNotification`
  is already a public dependency of `Rureal`. The accessor path uses the host's
  declaration/receiver check `CanDispatchScriptFunction` and normal `ProcessEvent`.

## Adapter contract

The owner creates and retains the adapter, for example as a native `UPROPERTY` or a
`TStrongObjectPtr`. The target is weak. A normal game-thread `BindToField(Target, Name)`
clears prior subscriptions, even if the new bind fails. Duplicate or reinstanced
objects do not inherit a live binding: explicitly rebind the intended new instance.
Class/policy replacement, invalid targets and removed script objects make lookup,
subscription, notification and typed access fail closed. Call `Unbind` to release any
remaining subscriptions. Repeated unbind is safe.

**Compatibility change:** this is not a general native memory editor. The target must
be a live host-tracked instance, not a template/CDO. The field must be declared by a
script class, single-valued, Blueprint-visible and writable. Native property thunks,
read-only/edit-const/defaults-only, protected, replicated/RepNotify, deprecated and
editor-only fields are refused, as are static arrays, containers and unsupported types.
A hidden property or an arbitrary native `int32` that previously happened to match by
name is not admitted. Do not use the adapter to bypass another property's write policy.

| Script field | Adapter methods | Semantics |
| --- | --- | --- |
| `int32` | `GetInt32`, `SetInt32` | Ordinary storage or a matched pair of declared script accessors. |
| `int64` | `GetInt64`, `SetInt64` | Exact signed value, no conversion to `double`. |
| `bool` | `GetBool`, `SetBool` | `FBoolProperty` access, not a reinterpretation of the storage byte. |
| `FString` | `GetString`, `SetString` | Owned string copy. |
| `FName` | `GetNameValue`, `SetNameValue` | UE name equality. |

A typed mismatch is rejected, not converted. Failed native reads leave their output
unchanged. No-op writes succeed without notification. Explicit `NotifyFieldChanged`
broadcasts without writing. **Direct** script, Blueprint or editor writes are not
intercepted. There is no automatic routing, owner creation, replication dirty marking,
listener migration or multi-field aggregation.

### Paired int32 accessors

Both names must come from the property descriptor; one-sided declarations and
free-form `BlueprintGetter`/`BlueprintSetter` metadata do not authorize storage or
function dispatch. Both reflected functions must be registered public native script
thunks on the field's declaring class with exactly one plain `int32` slot: a return
for the getter or a by-value input for the setter. No static, network, event, delegate,
exec, authority/cosmetic-only, shadowed, out/ref setter or type-coercing route is used.

`SetInt32` reads the visible value first, skips the setter on equality, then invokes
the setter and reads back through the getter. It signals once only if the **observed**
value changed. Normalization can turn a different request into a successful no-op.
The adapter checks the receiver, declaration, reflection generation, scoped script
exceptions and successful thunk count across `ProcessEvent` (which returns void).
It requires a single successful
entry; recursive/shared-thunk dispatch is not a supported accessor contract. Do not
use accessors with side effects in the getter. A failed setter or failed readback
suppresses notification; it cannot roll back side effects already performed by script.

### Subscribers and lifetime

Use the instance descriptor's `GetField(Adapter->GetClass(), Name)` or native
`GetFieldId()` and subscribe with `AddFieldValueChangedDelegate`. `GetFieldId()` is
native because `FFieldId` is not a UHT type. The event sender is the adapter. Both the
name and index zero must match, even though UE compares `FFieldId` by name alone.
Re-adding a delegate with the same handle replaces it; separately created delegates
remain independent. Remove by handle or by a bound user object. Use `CreateWeakLambda`
for an object-owned subscriber; captured raw pointers have no lifetime guarantee.

All operations belong on the game thread. Reads are allowed during delivery, but nested
writes, binds, subscription adds and broadcasts on the same adapter are refused.
`Unbind` during delivery takes effect after the current broadcast, so an executing
lambda's captures are not destroyed underneath it. No FieldNotify lock protects
cross-thread use. Explicit teardown and a fresh subscription are required on rebind.

## Fixture source

`Source/Rureal/Private/Runtime/RsFieldNotifyAdapterTest.cpp` builds unique V2
registrations with owned tables. They use C++ ABI callbacks instead of a staged Rust
library and persist until host teardown; no saved asset or Template project is needed.
These are source anchors for an M6-06 trace: the `Install` call in
`RsScriptClasses.cpp`, the adapter methods in `RsFieldNotifyAdapter.cpp`, and this
fixture file. They are not review results, and no `Reviewed` round is claimed here.

- `Rureal.Runtime.FieldNotifyAdapter`: previous behavior plus native-interface separation,
  wrong-index rejection, duplicate handles, repeat removal and class-policy replacement
  invalidation.
- `Rureal.Runtime.FieldNotifyAdapterSafety`: real registered getter and setter, clamping,
  transformed storage, a second receiver, pre-read and post-setter invalidation, typed round trips,
  mismatches, failed rebind, deferred unbind and expired target/descriptor. The getter
  returns storage plus ten, while the setter clamps to `[10, 99]` and subtracts ten;
  raw slot access cannot satisfy the assertions. A dedicated `-1` setter sentinel tests
  failed readback after an already completed write.
- `Rureal.Runtime.FieldNotifyInterfaceRejection`: the interface array must not bypass the
  existing property-flag rejection. This negative fixture expects the specific rejection.

These are automation names, not results. A future run must include the host integration
above. No assertion here covers automatic MVVM discovery, a generated Rust call site,
true DLL reload, actual packaging or arbitrary Blueprint accessor functions.
