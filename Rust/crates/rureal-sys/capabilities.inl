// Shared by RsInterop.h, Rureal.cpp and rureal-sys/build.rs. No include guard.
// Rows: C++/Rust constant suffix, bit index, human-readable diagnostic label.
RUREAL_CAPABILITY(TaskSchedulerV2, 0, "task scheduler v2")
RUREAL_CAPABILITY(ModuleDependencies, 1, "module dependencies")
RUREAL_CAPABILITY(LoadOrderFile, 2, "load order file")
RUREAL_CAPABILITY(UnloadableModules, 3, "unloadable modules")
RUREAL_CAPABILITY(TaskDiagnostics, 4, "task diagnostics")
RUREAL_CAPABILITY(ReentrancyGuard, 5, "reentrancy guard")
RUREAL_CAPABILITY(HostDiagnostics, 6, "host diagnostics")
RUREAL_CAPABILITY(StructuredErrors, 7, "structured errors")
RUREAL_CAPABILITY(ClassModuleInfo, 8, "class module info")
RUREAL_CAPABILITY(DescriptorExtensions, 9, "descriptor extensions")
RUREAL_CAPABILITY(DirectBindings, 10, "direct bindings")
