#include "Interop/RsGeneratedGlue.h"

#include "Interop/RsInterop.h"

// 生成胶水位于中间目录；干净检出可无文件编译，聚合文件由
// Rureal.Build.cs 的目标私有包含路径解析。
#if __has_include("RurealGeneratedGlue.inl")
#define RUREAL_GENERATED_GLUE_AVAILABLE 1
#define RUREAL_EXPECTED_HOST_ABI_VERSION Rureal::Interop::AbiVersion
#define RUREAL_EXPECTED_CLASS_ABI_VERSION Rureal::Interop::ScriptAbiVersion
#define RUREAL_EXPECTED_DESCRIPTOR_ABI_VERSION Rureal::Interop::ScriptTypeAbiVersion
#include "RurealGeneratedGlue.inl"
#undef RUREAL_EXPECTED_DESCRIPTOR_ABI_VERSION
#undef RUREAL_EXPECTED_CLASS_ABI_VERSION
#undef RUREAL_EXPECTED_HOST_ABI_VERSION
#else
#define RUREAL_GENERATED_GLUE_AVAILABLE 0
#endif

namespace Rureal::Generated
{
	bool HasGeneratedGlue() noexcept
	{
		return RUREAL_GENERATED_GLUE_AVAILABLE != 0;
	}

	const char* GetGeneratedAbiFingerprint() noexcept
	{
#if RUREAL_GENERATED_GLUE_AVAILABLE
		return ActiveTarget::RurealGeneratedAbiFingerprint;
#else
		return "";
#endif
	}
}

#undef RUREAL_GENERATED_GLUE_AVAILABLE
