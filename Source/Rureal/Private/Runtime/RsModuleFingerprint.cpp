#include "Runtime/RsModuleFingerprint.h"

#include "HAL/PlatformProcess.h"
#include "Interop/RsGeneratedGlue.h"
#include "Rureal.h"

namespace Rureal::Internal
{
	namespace
	{
		constexpr TCHAR FingerprintExportSymbol[] = TEXT("rureal_generated_abi_fingerprint");
		using FRsGeneratedAbiFingerprintFn = Rureal::Interop::HostAbi::EntryUtf8 (*)();

		bool HasNonEmptyText(const ANSICHAR* Text)
		{
			return Text != nullptr && Text[0] != '\0';
		}
	}

	FRsFingerprintVerification EvaluateGeneratedAbiFingerprint(
		bool bHostGluePresent,
		const ANSICHAR* HostFingerprint,
		bool bModuleExportPresent,
		const ANSICHAR* ModuleFingerprint)
	{
		FRsFingerprintVerification Result;
		if (!bHostGluePresent || !HasNonEmptyText(HostFingerprint))
		{
			Result.Outcome = FRsFingerprintVerification::EOutcome::HostGlueUnavailable;
			Result.Diagnostic = TEXT("host has no generated ABI glue fingerprint; using the legacy module handshake path.");
			return Result;
		}

		if (!bModuleExportPresent)
		{
			Result.Outcome = FRsFingerprintVerification::EOutcome::MissingModuleExport;
			Result.Diagnostic = FString::Printf(
				TEXT("missing export '%s'; rebuild and restage the module against this Rureal host."),
				FingerprintExportSymbol);
			return Result;
		}
		if (!HasNonEmptyText(ModuleFingerprint))
		{
			Result.Outcome = FRsFingerprintVerification::EOutcome::EmptyModuleFingerprint;
			Result.Diagnostic = FString::Printf(
				TEXT("export '%s' returned an empty fingerprint; rebuild and restage the module against this Rureal host."),
				FingerprintExportSymbol);
			return Result;
		}

		const FString HostText(UTF8_TO_TCHAR(HostFingerprint));
		const FString ModuleText(UTF8_TO_TCHAR(ModuleFingerprint));
		if (!HostText.Equals(ModuleText, ESearchCase::CaseSensitive))
		{
			Result.Outcome = FRsFingerprintVerification::EOutcome::Mismatch;
			Result.Diagnostic = FString::Printf(
				TEXT("generated ABI fingerprint mismatch (host '%s', module '%s'); rebuild and restage the module against this Rureal host."),
				*HostText, *ModuleText);
			return Result;
		}

		Result.Outcome = FRsFingerprintVerification::EOutcome::Matched;
		return Result;
	}

	FRsFingerprintVerification VerifyLoadedModuleGeneratedAbiFingerprint(
		void* LibraryHandle,
		const FString& ModuleName,
		const FString& LibraryPath)
	{
		FRsFingerprintVerification Result;
		const bool bHostGluePresent = Rureal::Generated::HasGeneratedGlue();
		const ANSICHAR* HostFingerprint = bHostGluePresent
			? Rureal::Generated::GetGeneratedAbiFingerprint() : nullptr;
		if (!bHostGluePresent || !HasNonEmptyText(HostFingerprint))
		{
			Result.Outcome = FRsFingerprintVerification::EOutcome::HostGlueUnavailable;
			Result.Diagnostic = FString::Printf(
				TEXT("Rureal module '%s' (%s): host has no generated ABI glue fingerprint; skipping the module fingerprint handshake (legacy path)."),
				*ModuleName, *LibraryPath);
			return Result;
		}

		if (LibraryHandle == nullptr)
		{
			Result.Outcome = FRsFingerprintVerification::EOutcome::MissingModuleExport;
			Result.Diagnostic = FString::Printf(
				TEXT("Rureal module '%s' (%s): missing library handle for export '%s'; rebuild and restage the module against this Rureal host."),
				*ModuleName, *LibraryPath, FingerprintExportSymbol);
			return Result;
		}

		void* ExportAddress = FPlatformProcess::GetDllExport(LibraryHandle, FingerprintExportSymbol);
		const bool bExportPresent = ExportAddress != nullptr;
		const ANSICHAR* ModuleFingerprint = nullptr;
		if (bExportPresent)
		{
			const auto Export = reinterpret_cast<FRsGeneratedAbiFingerprintFn>(ExportAddress);
			ModuleFingerprint = Export != nullptr ? Export() : nullptr;
		}

		Result = EvaluateGeneratedAbiFingerprint(
			true, HostFingerprint, bExportPresent, ModuleFingerprint);
		Result.Diagnostic = FString::Printf(
			TEXT("Rureal module '%s' (%s): %s"),
			*ModuleName, *LibraryPath, *Result.Diagnostic);
		return Result;
	}

	void ReportGeneratedAbiFingerprintVerification(
		const FString& ModuleName,
		const FString& LibraryPath,
		const FRsFingerprintVerification& Verification)
	{
		if (Verification.Outcome == FRsFingerprintVerification::EOutcome::Matched)
		{
			return;
		}
		if (Verification.Outcome == FRsFingerprintVerification::EOutcome::HostGlueUnavailable)
		{
			UE_LOG(LogRureal, Warning, TEXT("%s"), *Verification.Diagnostic);
			return;
		}
		UE_LOG(LogRureal, Error, TEXT("%s"), *Verification.Diagnostic);
	}
}
