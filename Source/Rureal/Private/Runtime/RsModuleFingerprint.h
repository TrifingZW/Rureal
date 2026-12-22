#pragma once

#include "CoreMinimal.h"
#include "Interop/RsHostAbi.h"

namespace Rureal::Internal
{
	struct FRsFingerprintVerification
	{
		enum class EOutcome : uint8
		{
			Matched,
			HostGlueUnavailable,
			MissingModuleExport,
			EmptyModuleFingerprint,
			Mismatch,
		};

		EOutcome Outcome = EOutcome::Mismatch;
		FString Diagnostic;

		bool IsAccepted() const
		{
			return Outcome == EOutcome::Matched || Outcome == EOutcome::HostGlueUnavailable;
		}
	};

	/**
	 * 比较宿主生成胶水指纹与模块导出指纹。
	 *
	 * 宿主缺少生成胶水时走旧路径（无法比较）；宿主有胶水时模块必须导出
	 * 非空且完全一致的 `sha256:...` 字符串，否则拒绝加载。
	 */
	FRsFingerprintVerification EvaluateGeneratedAbiFingerprint(
		bool bHostGluePresent,
		const ANSICHAR* HostFingerprint,
		bool bModuleExportPresent,
		const ANSICHAR* ModuleFingerprint);

	FRsFingerprintVerification VerifyLoadedModuleGeneratedAbiFingerprint(
		void* LibraryHandle,
		const FString& ModuleName,
		const FString& LibraryPath);

	void ReportGeneratedAbiFingerprintVerification(
		const FString& ModuleName,
		const FString& LibraryPath,
		const FRsFingerprintVerification& Verification);
}
