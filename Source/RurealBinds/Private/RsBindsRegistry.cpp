#include "RsBindsRegistry.h"

DEFINE_LOG_CATEGORY(LogRurealBinds);

TMap<FName, TArray<FRsBoundFunction>>& FRsBindsRegistry::GetStorage()
{
	static TMap<FName, TArray<FRsBoundFunction>> Storage;
	return Storage;
}

const FRsBoundFunction& FRsBindsRegistry::RegisterBoundFunction(const FName& BinderName, const FName& FunctionName, void* FunctionPointer, int32 ParameterSize)
{
	TArray<FRsBoundFunction>& Functions = GetStorage().FindOrAdd(BinderName);
	return Functions.Emplace_GetRef(FunctionName, ParameterSize, FunctionPointer);
}

void* FRsBindsRegistry::GetBoundFunction(const ANSICHAR* BinderName, const ANSICHAR* FunctionName, int32 ParameterSize)
{
	if (BinderName == nullptr || FunctionName == nullptr)
	{
		return nullptr;
	}

	const FName Binder(UTF8_TO_TCHAR(BinderName));
	const FName Function(UTF8_TO_TCHAR(FunctionName));

	const TArray<FRsBoundFunction>* Functions = GetStorage().Find(Binder);
	if (Functions == nullptr)
	{
		UE_LOG(LogRurealBinds, Error, TEXT("Unknown binder '%s' requested by a Rureal library."), *Binder.ToString());
		return nullptr;
	}

	for (const FRsBoundFunction& Candidate : *Functions)
	{
		if (Candidate.Name != Function)
		{
			continue;
		}

		if (Candidate.ParameterSize != ParameterSize)
		{
			UE_LOG(LogRurealBinds, Error, TEXT("Parameter size mismatch for %s.%s (host %d, library %d)."),
				*Binder.ToString(), *Function.ToString(), Candidate.ParameterSize, ParameterSize);
			return nullptr;
		}

		return Candidate.FunctionPointer;
	}

	UE_LOG(LogRurealBinds, Error, TEXT("Unknown function %s.%s requested by a Rureal library."), *Binder.ToString(), *Function.ToString());
	return nullptr;
}

void FRsBindsRegistry::LogRegisteredFunctions()
{
	for (const TPair<FName, TArray<FRsBoundFunction>>& Pair : GetStorage())
	{
		for (const FRsBoundFunction& Function : Pair.Value)
		{
			UE_LOG(LogRurealBinds, Verbose, TEXT("bound %s.%s (%d bytes)"), *Pair.Key.ToString(), *Function.Name.ToString(), Function.ParameterSize);
		}
	}
}

void FRsBindsRegistry::DumpRegisteredFunctions()
{
	int32 Total = 0;
	for (const TPair<FName, TArray<FRsBoundFunction>>& Pair : GetStorage())
	{
		UE_LOG(LogRurealBinds, Log, TEXT("binder %s: %d function(s)"), *Pair.Key.ToString(), Pair.Value.Num());
		for (const FRsBoundFunction& Function : Pair.Value)
		{
			UE_LOG(LogRurealBinds, Log, TEXT("  %s.%s (%d bytes)"), *Pair.Key.ToString(), *Function.Name.ToString(), Function.ParameterSize);
			++Total;
		}
	}
	UE_LOG(LogRurealBinds, Log, TEXT("binder total: %d function(s)."), Total);
}
