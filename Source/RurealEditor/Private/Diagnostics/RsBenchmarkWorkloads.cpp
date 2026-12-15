#include "Diagnostics/RsBenchmarkWorkloads.h"
#include "Diagnostics/RsBenchmarkNativeActor.h"

#include "Algo/Reverse.h"
#include "HAL/PlatformTime.h"
#include "Types/RsFunction.h"
#include "UObject/UnrealType.h"

namespace Rureal::Benchmark
{
	namespace
	{
		enum class EKind : uint8 { Int32, String, Matrix, Strings, Integers };

		struct FSlot
		{
			FName Name;
			EKind Kind;
			EPropertyFlags Direction;
		};

		using FSignature = TArray<FSlot, TInlineAllocator<4>>;
		using FLayout = TArray<const FProperty*, TInlineAllocator<4>>;

		/** 在计时前构造期望签名，不借用任何一端的布局或偏移。 */
		FSignature SignatureFor(EWorkload Workload)
		{
			constexpr EPropertyFlags Ref = CPF_OutParm | CPF_ReferenceParm;
			constexpr EPropertyFlags Return = CPF_OutParm | CPF_ReturnParm;
			switch (Workload)
			{
			case EWorkload::Noop:
				return {};
			case EWorkload::Int32Identity:
				return {{TEXT("Value"), EKind::Int32, CPF_None}, {NAME_None, EKind::Int32, Return}};
			case EWorkload::Int32Ref:
				return {{TEXT("Value"), EKind::Int32, Ref}};
			case EWorkload::Int32Out:
				return {{TEXT("Value"), EKind::Int32, CPF_OutParm}};
			case EWorkload::StringIdentity:
				return {{TEXT("Value"), EKind::String, CPF_None}, {NAME_None, EKind::String, Return}};
			case EWorkload::StringOut:
				return {{TEXT("Value"), EKind::String, CPF_None}, {TEXT("Output"), EKind::String, CPF_OutParm}};
			case EWorkload::Mixed:
				return {{TEXT("Input"), EKind::Int32, CPF_None}, {TEXT("Value"), EKind::Int32, Ref},
					{TEXT("Output"), EKind::Int32, CPF_OutParm}, {NAME_None, EKind::Int32, Return}};
			case EWorkload::Matrix:
				return {{TEXT("Value"), EKind::Matrix, CPF_None}, {NAME_None, EKind::Matrix, Return}};
			case EWorkload::Strings:
				return {{TEXT("Value"), EKind::Strings, Ref}};
			case EWorkload::Batch:
				return {{TEXT("Value"), EKind::Integers, Ref}};
			}
			checkNoEntry();
			return {};
		}

		template <typename T>
		bool Fits(const FProperty& Property)
		{
			return Property.GetSize() == int32(sizeof(T)) && Property.GetOffset_ForUFunction() % int32(alignof(T)) == 0;
		}

		bool MatchesType(const FProperty& Property, EKind Kind)
		{
			switch (Kind)
			{
			case EKind::Int32:
				return CastField<FIntProperty>(&Property) && Fits<int32>(Property);
			case EKind::String:
				return CastField<FStrProperty>(&Property) && Fits<FString>(Property);
			case EKind::Matrix:
			{
				const FStructProperty* Struct = CastField<FStructProperty>(&Property);
				return Struct && Struct->Struct && Struct->Struct->GetPathName() == TEXT("/Script/CoreUObject.Matrix")
					&& Fits<FMatrix>(Property);
			}
			case EKind::Strings:
			case EKind::Integers:
			{
				const FArrayProperty* Array = CastField<FArrayProperty>(&Property);
				if (!Array || !Array->Inner || Array->Inner->ArrayDim != 1)
				{
					return false;
				}
				return Kind == EKind::Strings
					? Fits<TArray<FString>>(Property) && CastField<FStrProperty>(Array->Inner) && Array->Inner->GetSize() == int32(sizeof(FString))
					: Fits<TArray<int32>>(Property) && CastField<FIntProperty>(Array->Inner) && Array->Inner->GetSize() == int32(sizeof(int32));
			}
			}
			return false;
		}

		/** 冷阶段只包含类内函数查找和本次新建的调用布局。跳板来源检查在计时后做。 */
		UFunction* Resolve(UClass* Class, FName Name, const FSignature& Signature, FLayout& Layout)
		{
			UFunction* Function = Class->FindFunctionByName(Name, EIncludeSuperFlag::ExcludeSuper);
			if (!Function || Function->GetOuter() != Class || Function->HasAnyFunctionFlags(FUNC_Static | FUNC_Net | FUNC_Delegate)
				|| Function->NumParms != Signature.Num() || (Function->ParmsSize == 0) != Signature.IsEmpty()
				|| (!Signature.IsEmpty() && (Function->GetMinAlignment() <= 0 || !FMath::IsPowerOfTwo(Function->GetMinAlignment()))))
			{
				return nullptr;
			}

			constexpr EPropertyFlags Direction = CPF_ConstParm | CPF_OutParm | CPF_ReferenceParm | CPF_ReturnParm;
			int32 End = 0;
			const FProperty* Return = nullptr;
			for (TFieldIterator<FProperty> It(Function, EFieldIteratorFlags::ExcludeSuper); It; ++It)
			{
				const FProperty* Property = *It;
				if (!Property->HasAnyPropertyFlags(CPF_Parm))
				{
					continue; // K2 的局部变量不属于调用方。
				}
				if (!Signature.IsValidIndex(Layout.Num()))
				{
					return nullptr;
				}
				const FSlot& Expected = Signature[Layout.Num()];
				const int32 Offset = Property->GetOffset_ForUFunction();
				if ((!Expected.Name.IsNone() && Property->GetFName() != Expected.Name)
					|| (Property->GetPropertyFlags() & Direction) != Expected.Direction || Property->ArrayDim != 1
					|| Offset < End || Property->GetSize() <= 0 || Offset > int32(Function->ParmsSize) - Property->GetSize()
					|| !MatchesType(*Property, Expected.Kind))
				{
					return nullptr;
				}
				if (Property->HasAnyPropertyFlags(CPF_ReturnParm))
				{
					Return = Property;
				}
				End = Offset + Property->GetSize();
				Layout.Add(Property);
			}
			return Layout.Num() == Signature.Num() && Return == Function->GetReturnProperty() ? Function : nullptr;
		}

		/** 每次调用独立哨兵；只有 BumpI32 像原基准一样把更新值传给下一次调用。 */
		class FFrames
		{
		public:
			FFrames(const UFunction& Function, const FLayout& InLayout, EWorkload InWorkload)
				: Layout(InLayout), Workload(InWorkload)
			{
				if (Layout.IsEmpty())
				{
					return;
				}
				const int32 Alignment = FMath::Max<int32>(alignof(FMatrix), Function.GetMinAlignment());
				const int32 FrameSize = Align(int32(Function.ParmsSize), Alignment);
				if (Workload != EWorkload::Int32Ref)
				{
					Stride = FrameSize;
				}
				const SIZE_T Size = SIZE_T(FrameSize) * FrameCount(Iterations);
				Data = static_cast<uint8*>(FMemory::Malloc(Size, Alignment));
				FMemory::Memzero(Data, Size);
				for (int32 Index = 0; Index < FrameCount(Iterations); ++Index)
				{
					for (const FProperty* Property : Layout)
					{
						Property->InitializeValue_InContainer(At(Index));
					}
				}
			}

			~FFrames()
			{
				for (int32 Index = 0; Index < FrameCount(Iterations); ++Index)
				{
					for (int32 Position = Layout.Num() - 1; Position >= 0; --Position)
					{
						Layout[Position]->DestroyValue_InContainer(At(Index));
					}
				}
				FMemory::Free(Data);
			}

			FFrames(const FFrames&) = delete;
			FFrames& operator=(const FFrames&) = delete;

			uint8* At(int32 Index) const
			{
				return Data ? Data + SIZE_T(Index) * Stride : nullptr;
			}

			void Seed(int32 Count, int32 SeedValue)
			{
				for (int32 Index = 0; Index < FrameCount(Count); ++Index)
				{
					const int32 Variant = Index % UE_ARRAY_COUNT(StringInputs);
					switch (Workload)
					{
					case EWorkload::Int32Identity:
						Slot<int32>(Index, 0) = SeedValue;
						Slot<int32>(Index, 1) = ~SeedValue;
						break;
					case EWorkload::Int32Ref:
					case EWorkload::Int32Out:
						Slot<int32>(Index, 0) = SeedValue;
						break;
					case EWorkload::StringIdentity:
					case EWorkload::StringOut:
						Slot<FString>(Index, 0) = StringInputs[Variant];
						Slot<FString>(Index, 1) = TEXT("untouched-return");
						break;
					case EWorkload::Mixed:
						Slot<int32>(Index, 0) = SeedValue;
						Slot<int32>(Index, 1) = Index + 17;
						Slot<int32>(Index, 2) = OutMarker;
						Slot<int32>(Index, 3) = OutMarker;
						break;
					case EWorkload::Matrix:
						Slot<FMatrix>(Index, 0) = MatrixFor(SeedValue + Index);
						Slot<FMatrix>(Index, 1) = FMatrix::Identity;
						break;
					case EWorkload::Strings:
						Slot<TArray<FString>>(Index, 0) = {StringInputs[Variant], TEXT(""), StringInputs[1 - Variant]};
						break;
					case EWorkload::Batch:
					{
						TArray<int32>& Values = Slot<TArray<int32>>(Index, 0);
						Values.Reset(BatchSize);
						for (int32 Item = 0; Item < BatchSize; ++Item)
						{
							Values.Add(SeedValue + Index - Item);
						}
						break;
					}
					case EWorkload::Noop:
						break;
					}
				}
			}

			bool Check(int32 Count, int32 SeedValue) const
			{
				for (int32 Index = 0; Index < FrameCount(Count); ++Index)
				{
					if (!CheckFrame(Index, Count, SeedValue))
					{
						return false;
					}
				}
				return true;
			}

		private:
			int32 FrameCount(int32 Count) const
			{
				return Layout.IsEmpty() ? 0 : (Stride == 0 ? 1 : Count);
			}

			template <typename T>
			T& Slot(int32 Index, int32 Position) const
			{
				return *Layout[Position]->ContainerPtrToValuePtr<T>(At(Index));
			}

			static FMatrix MatrixFor(int32 SeedValue)
			{
				FMatrix Matrix;
				for (int32 Row = 0; Row < 4; ++Row)
				{
					for (int32 Column = 0; Column < 4; ++Column)
					{
						Matrix.M[Row][Column] = SeedValue + Row * 4 + Column + 0.25;
					}
				}
				return Matrix;
			}

			bool CheckFrame(int32 Index, int32 Count, int32 SeedValue) const
			{
				const int32 Variant = Index % UE_ARRAY_COUNT(StringInputs);
				switch (Workload)
				{
				case EWorkload::Int32Identity:
					return Slot<int32>(Index, 0) == SeedValue && Slot<int32>(Index, 1) == SeedValue;
				case EWorkload::Int32Ref:
					return Slot<int32>(Index, 0) == SeedValue + Count;
				case EWorkload::Int32Out:
					return Slot<int32>(Index, 0) == OutMarker;
				case EWorkload::StringIdentity:
				case EWorkload::StringOut:
					return Slot<FString>(Index, 0).Equals(StringInputs[Variant], ESearchCase::CaseSensitive)
						&& Slot<FString>(Index, 1).Equals(StringInputs[Variant], ESearchCase::CaseSensitive);
				case EWorkload::Mixed:
				{
					const int32 Updated = (Index + 17) ^ SeedValue;
					return Slot<int32>(Index, 0) == SeedValue && Slot<int32>(Index, 1) == Updated
						&& Slot<int32>(Index, 2) == ~Updated && Slot<int32>(Index, 3) == ~(Index + 17);
				}
				case EWorkload::Matrix:
				{
					const FMatrix Expected = MatrixFor(SeedValue + Index);
					return Slot<FMatrix>(Index, 0) == Expected && Slot<FMatrix>(Index, 1) == Expected;
				}
				case EWorkload::Strings:
				{
					const TArray<FString>& Values = Slot<TArray<FString>>(Index, 0);
					return Values.Num() == 3 && Values[0].Equals(StringInputs[1 - Variant], ESearchCase::CaseSensitive)
						&& Values[1].IsEmpty() && Values[2].Equals(StringInputs[Variant], ESearchCase::CaseSensitive);
				}
				case EWorkload::Batch:
				{
					const TArray<int32>& Values = Slot<TArray<int32>>(Index, 0);
					if (Values.Num() != BatchSize)
					{
						return false;
					}
					for (int32 Item = 0; Item < BatchSize; ++Item)
					{
						if (Values[Item] != SeedValue + Index - Item + 1)
						{
							return false;
						}
					}
					return true;
				}
				case EWorkload::Noop:
					return true;
				}
				return false;
			}

			const FLayout& Layout;
			EWorkload Workload;
			int32 Stride = 0;
			uint8* Data = nullptr;
		};

		double ElapsedNs(uint64 Start)
		{
			return FPlatformTime::ToSeconds64(FPlatformTime::Cycles64() - Start) * 1.0e9;
		}
	}

	const TCHAR* BlueprintUnavailableReason(EWorkload Workload)
	{
		switch (Workload)
		{
		case EWorkload::Noop:
		case EWorkload::Int32Identity:
		case EWorkload::Int32Out:
		case EWorkload::StringIdentity:
		case EWorkload::StringOut:
			return nullptr;
		case EWorkload::Int32Ref:
			return TEXT("K2 ref pins are pure inputs; no equivalent Blueprint write-back");
		case EWorkload::Mixed:
			return TEXT("K2 cannot express the combined ref+out+return write-back semantics equivalently");
		case EWorkload::Matrix:
			return TEXT("FMatrix is not a BlueprintType; K2 cannot pass or return the matrix by value");
		case EWorkload::Strings:
			return TEXT("no provably equivalent K2 array-mutation fixture exists for in-place FString array reversal");
		case EWorkload::Batch:
			return TEXT("no provably equivalent K2 batch array-mutation fixture exists for a 64-element int32 increment");
		}
		checkNoEntry();
		return nullptr;
	}

	FResult Measure(AActor* Actor, EImplementation Implementation, EWorkload Workload, FName FunctionName)
	{
		if (!IsValid(Actor) || Actor->IsActorBeingDestroyed())
		{
			return FResult::NotRun(TEXT("fixture actor unavailable"));
		}
		const FSignature Signature = SignatureFor(Workload);
		UClass* Class = Actor->GetClass();
		FLayout Layout;
		const uint64 ResolutionStart = FPlatformTime::Cycles64();
		UFunction* Function = Resolve(Class, FunctionName, Signature, Layout);
		FResult Result;
		Result.ResolutionNs = ElapsedNs(ResolutionStart);
		if (!Function)
		{
			return FResult::NotRun(TEXT("function missing or incompatible instance signature, direction or frame layout"));
		}
		if (Implementation == EImplementation::Blueprint)
		{
			if (Function->HasAnyFunctionFlags(FUNC_Native) || Function->Script.IsEmpty())
			{
				return FResult::NotRun(TEXT("no compiled K2 bytecode on the fixture class"));
			}
		}
		else if (!Function->HasAnyFunctionFlags(FUNC_Native) || !Function->GetNativeFunc())
		{
			return FResult::NotRun(TEXT("instance has no native dispatch thunk"));
		}
		if (Implementation == EImplementation::UnrealSharp
			&& Function->GetClass()->GetPathName() != TEXT("/Script/UnrealSharpCore.CSFunctionBase"))
		{
			return FResult::NotRun(TEXT("not an UnrealSharp managed function"));
		}

		FRsRustFunctionBinding* Binding = nullptr;
		if (Implementation == EImplementation::Rust)
		{
			URsFunction* Rust = Cast<URsFunction>(Function);
			Binding = Rust ? Rust->RustBinding : nullptr;
			if (!Binding || !Binding->Invoke || Binding->FunctionName != FunctionName
				|| Function->GetNativeFunc() != (Signature.IsEmpty() ? &URsFunction::InvokeRust : &URsFunction::InvokeRust_Params))
			{
				return FResult::NotRun(TEXT("missing generated Rureal reverse thunk"));
			}
			// Rust 通过 ParamOffsets 读取非返回槽，不能只验证调用方的反射布局。
			const int32 ParamCount = Layout.Num() - (Function->GetReturnProperty() ? 1 : 0);
			if (Binding->ParamOffsets.Num() != ParamCount)
			{
				return FResult::NotRun(TEXT("Rust binding parameter count mismatch"));
			}
			for (int32 Index = 0; Index < ParamCount; ++Index)
			{
				if (Binding->ParamOffsets[Index] != Layout[Index]->GetOffset_ForUFunction())
				{
					return FResult::NotRun(TEXT("Rust binding parameter offset mismatch"));
				}
			}
		}

		int32 UnusedCount = 0;
		TGuardValue<int32> RestoreCount(Binding ? Binding->InvokeCount : UnusedCount, 0);
		FFrames Frames(*Function, Layout, Workload);
		const auto Dispatch = [&](int32 Calls, int32 Seed, double* Sample) -> const TCHAR*
		{
			Frames.Seed(Calls, Seed);
			const int32 Before = Binding ? Binding->InvokeCount : 0;
			const uint64 Start = FPlatformTime::Cycles64();
			for (int32 Index = 0; Index < Calls; ++Index)
			{
				Actor->ProcessEvent(Function, Frames.At(Index));
			}
			const double Elapsed = ElapsedNs(Start);
			if (Sample)
			{
				*Sample = Elapsed / Calls;
				if (!FMath::IsFinite(*Sample) || *Sample <= 0)
				{
					return TEXT("invalid timed sample duration");
				}
			}
			if (Binding && Binding->InvokeCount - Before != Calls)
			{
				return TEXT("Rust successful invocation count mismatch");
			}
			if (!IsValid(Actor) || Actor->IsActorBeingDestroyed() || Actor->GetClass() != Class)
			{
				return TEXT("fixture actor invalidated during dispatch");
			}
			if (!Frames.Check(Calls, Seed))
			{
				return Sample ? TEXT("timed sample input, writeback or return mismatch")
					: TEXT("probe or warmup input, writeback or return mismatch");
			}
			return nullptr;
		};

		static_assert(Warmup <= Iterations && Iterations >= 2);
		for (int32 Seed : {-13, Input})
		{
			if (const TCHAR* Failure = Dispatch(2, Seed, nullptr))
			{
				return FResult::NotRun(Failure);
			}
		}
		if (const TCHAR* Failure = Dispatch(Warmup, Input, nullptr))
		{
			return FResult::NotRun(Failure);
		}
		Result.HotSamples.Reserve(SampleCount);
		for (int32 Index = 0; Index < SampleCount; ++Index)
		{
			double Sample = 0;
			if (const TCHAR* Failure = Dispatch(Iterations, Input, &Sample))
			{
				return FResult::NotRun(Failure);
			}
			Result.HotSamples.Add(Sample);
		}
		Result.HotSamples.Sort();
		return Result;
	}
}

void ARsBenchmarkNativeActor::BenchmarkNoop()
{
}

int32 ARsBenchmarkNativeActor::BenchmarkValue(int32 Value)
{
	return Value;
}

void ARsBenchmarkNativeActor::BumpI32(int32& Value)
{
	++Value;
}

void ARsBenchmarkNativeActor::WriteOutI32(int32& Value)
{
	Value = Rureal::Benchmark::OutMarker;
}

FString ARsBenchmarkNativeActor::BenchmarkString(FString Value)
{
	return Value;
}

void ARsBenchmarkNativeActor::BenchmarkStringOut(FString Value, FString& Output)
{
	Output = MoveTemp(Value);
}

int32 ARsBenchmarkNativeActor::BenchmarkMixed(int32 Input, int32& Value, int32& Output)
{
	Value ^= Input;
	Output = ~Value;
	return Input ^ Output;
}

FMatrix ARsBenchmarkNativeActor::BenchmarkMatrix(FMatrix Value)
{
	return Value;
}

void ARsBenchmarkNativeActor::BenchmarkStrings(TArray<FString>& Value)
{
	Algo::Reverse(Value);
}

void ARsBenchmarkNativeActor::BenchmarkBatch(TArray<int32>& Value)
{
	for (int32& Item : Value)
	{
		++Item;
	}
}
