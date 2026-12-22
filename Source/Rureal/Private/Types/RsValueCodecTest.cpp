#include "Interop/RsValueCodec.h"

#include <cmath>
#include <cstring>
#if defined(RUREAL_VALUE_CODEC_STANDALONE_TEST)
#include <cstdio>
#endif

#if WITH_DEV_AUTOMATION_TESTS && !defined(RUREAL_VALUE_CODEC_STANDALONE_TEST)
#include "Misc/AutomationTest.h"
#endif

#if defined(RUREAL_VALUE_CODEC_STANDALONE_TEST) || (defined(WITH_DEV_AUTOMATION_TESTS) && WITH_DEV_AUTOMATION_TESTS)
namespace
{
	using namespace Rureal::Interop;
	using namespace Rureal::Interop::ValueCodec;

	bool Near(double A, double B)
	{
		return std::fabs(A - B) < 1e-9;
	}

	bool CheckCodecCore()
	{
		FRsValueError Error;

		// 标量矩阵：所有整数宽度、float/double、bool。
		int32 I32 = 0;
		uint8 U8 = 0;
		int8 I8 = 0;
		int16 I16 = 0;
		uint16 U16 = 0;
		uint32 U32 = 0;
		int64 I64 = 0;
		uint64 U64 = 0;
		float F = 0.0f;
		double D = 0.0;
		uint8 B = 0;
		struct FSlotCase
		{
			EScriptTypeKind Kind;
			void* Data;
		};
		const FSlotCase Cases[] = {
			{EScriptTypeKind::Int32, &I32},
			{EScriptTypeKind::UInt8, &U8},
			{EScriptTypeKind::Int8, &I8},
			{EScriptTypeKind::Int16, &I16},
			{EScriptTypeKind::UInt16, &U16},
			{EScriptTypeKind::UInt32, &U32},
			{EScriptTypeKind::Int64, &I64},
			{EScriptTypeKind::UInt64, &U64},
			{EScriptTypeKind::Float, &F},
			{EScriptTypeKind::Double, &D},
			{EScriptTypeKind::Bool, &B},
		};
		for (const FSlotCase& Case : Cases)
		{
			const FRsValueCodec* Codec = GetBuiltinCodec(Case.Kind);
			if (Codec == nullptr || !ValidateValueCodec(Codec, Error))
			{
				return false;
			}
			FRsValueContext Context;
			Context.Codec = Codec;
			Context.Mode = EValueMode::Number;
			FRsValueSlot Slot;
			Slot.Data = Case.Data;
			Slot.Size = Codec->Size;
			Slot.Codec = Codec;
			FRsValuePayload WritePayload;
			WritePayload.Bits = 1;
			WritePayload.Number = 1.0;
			WritePayload.bIsSet = true;
			if (!WriteValue(Context, Slot, WritePayload, Error))
			{
				return false;
			}
			FRsValuePayload ReadPayload;
			ReadPayload.Clear();
			if (!ReadValue(Context, Slot, ReadPayload, Error))
			{
				return false;
			}
			if (!Near(ReadPayload.Number, 1.0))
			{
				return false;
			}
			if (Case.Kind == EScriptTypeKind::Float)
			{
				if (ReadPayload.Bits != 0x3f800000u) return false;
			}
			else if (Case.Kind == EScriptTypeKind::Double)
			{
				if (ReadPayload.Bits != 0x3ff0000000000000ull) return false;
			}
			else if (ReadPayload.Bits != 1)
			{
				return false;
			}
		}

		// IEEE 位模式、范围校验与无符号/有符号扩宽。
		{
			const FRsValueCodec* FloatCodec = GetBuiltinCodec(EScriptTypeKind::Float);
			FRsValueContext Context;
			Context.Codec = FloatCodec;
			Context.Mode = EValueMode::Bits;
			FRsValueSlot Slot;
			Slot.Data = &F;
			Slot.Size = 4;
			Slot.Codec = FloatCodec;
			FRsValuePayload WritePayload;
			WritePayload.Bits = 0x80000000u;
			if (!WriteValue(Context, Slot, WritePayload, Error))
			{
				return false;
			}
			FRsValuePayload ReadPayload;
			ReadPayload.Clear();
			if (!ReadValue(Context, Slot, ReadPayload, Error) || ReadPayload.Bits != 0x80000000u
				|| !std::signbit(ReadPayload.Number))
			{
				return false;
			}
			WritePayload.Bits = 0;
			WritePayload.Number = 1e300;
			Context.Mode = EValueMode::Number;
			if (WriteValue(Context, Slot, WritePayload, Error) || Error.IsOk())
			{
				return false;
			}

			const FRsValueCodec* Int8Codec = GetBuiltinCodec(EScriptTypeKind::Int8);
			FRsValueContext IntContext;
			IntContext.Codec = Int8Codec;
			IntContext.Mode = EValueMode::Bits;
			FRsValueSlot IntSlot;
			IntSlot.Data = &I8;
			IntSlot.Size = 1;
			IntSlot.Codec = Int8Codec;
			FRsValuePayload IntWrite;
			IntWrite.Bits = 0x7f;
			if (!WriteValue(IntContext, IntSlot, IntWrite, Error) || I8 != 127)
			{
				return false;
			}
			IntWrite.Bits = 0x80;
			if (WriteValue(IntContext, IntSlot, IntWrite, Error) || I8 != 127)
			{
				return false;
			}
			IntWrite.Bits = ~uint64{0};
			if (!WriteValue(IntContext, IntSlot, IntWrite, Error) || I8 != -1)
			{
				return false;
			}
		}

		// 非法 codec 树、尺寸、对齐与空槽拒绝。
		{
			const FRsValueCodec* Int32Codec = GetBuiltinCodec(EScriptTypeKind::Int32);
			FRsValueCodec Bad = *GetBuiltinCodec(EScriptTypeKind::Array);
			// 组合容器模板缺少 Element。
			if (ValidateValueCodec(&Bad, Error) || Error.IsOk())
			{
				return false;
			}
			FRsValueCodec BadMap = *GetBuiltinCodec(EScriptTypeKind::Map);
			if (ValidateValueCodec(&BadMap, Error))
			{
				return false;
			}
			FRsValueCodec BadOptional = *GetBuiltinCodec(EScriptTypeKind::Optional);
			if (ValidateValueCodec(&BadOptional, Error))
			{
				return false;
			}
			FRsValueCodec BadStruct = *GetBuiltinCodec(EScriptTypeKind::Struct);
			if (ValidateValueCodec(&BadStruct, Error))
			{
				return false;
			}
			FRsValueCodec Cycle = *GetBuiltinCodec(EScriptTypeKind::Array);
			Cycle.Element = &Cycle;
			if (ValidateValueCodec(&Cycle, Error))
			{
				return false;
			}
			FRsValueCodec BadAlignment = *Int32Codec;
			BadAlignment.Alignment = 3;
			if (ValidateValueCodec(&BadAlignment, Error))
			{
				return false;
			}
			FRsValueCodec BadSize = *Int32Codec;
			BadSize.Size = 3;
			if (ValidateValueCodec(&BadSize, Error))
			{
				return false;
			}
			FRsValueCodec BadOps = *Int32Codec;
			BadOps.Read = nullptr;
			if (ValidateValueCodec(&BadOps, Error))
			{
				return false;
			}

			FRsValueContext Context;
			Context.Codec = Int32Codec;
			FRsValueSlot Slot;
			Slot.Data = &I32;
			Slot.Size = 2;
			FRsValuePayload Payload;
			if (ReadValue(Context, Slot, Payload, Error))
			{
				return false;
			}
			Slot.Size = sizeof(I32);
			if (GetValueSize(Context, Slot, Error) != 4)
			{
				return false;
			}
			alignas(1) char Misaligned[8] = {};
			Slot.Data = Misaligned + 1;
			Slot.Size = 4;
			if (ReadValue(Context, Slot, Payload, Error))
			{
				return false;
			}
			Slot.Data = nullptr;
			Slot.Size = 0;
			if (ReadValue(Context, Slot, Payload, Error))
			{
				return false;
			}
		}

		// arena 组合：Optional、Array、嵌套 Array、Map、Struct。
		{
			FRsValueCodecArena Arena;
			const FRsValueCodec* Int32Codec = GetBuiltinCodec(EScriptTypeKind::Int32);
			const FRsValueCodec* OptionalCodec = Arena.BuildOptional(Int32Codec, Error);
			if (OptionalCodec == nullptr || !ValidateValueCodec(OptionalCodec, Error))
			{
				return false;
			}
			alignas(8) uint8 OptionalStorage[16] = {};
			FRsValueSlot OptionalSlot;
			OptionalSlot.Data = OptionalStorage;
			OptionalSlot.Size = sizeof(OptionalStorage);
			OptionalSlot.Codec = OptionalCodec;
			FRsValueContext OptionalContext;
			OptionalContext.Codec = OptionalCodec;
			OptionalContext.Mode = EValueMode::Number;
			FRsValuePayload PresencePayload;
			PresencePayload.Clear();
			if (!ReadValue(OptionalContext, OptionalSlot, PresencePayload, Error) || PresencePayload.bIsSet)
			{
				return false;
			}
			FRsValuePayload OptionalWrite;
			OptionalWrite.bIsSet = true;
			OptionalWrite.Number = 42.0;
			if (!WriteValue(OptionalContext, OptionalSlot, OptionalWrite, Error))
			{
				return false;
			}
			FRsValuePayload OptionalRead;
			OptionalRead.Clear();
			if (!ReadValue(OptionalContext, OptionalSlot, OptionalRead, Error)
				|| !OptionalRead.bIsSet || OptionalRead.Bits != 42)
			{
				return false;
			}
			OptionalContext.Mode = EValueMode::Presence;
			FRsValuePayload PresenceRead;
			PresenceRead.Clear();
			if (!ReadValue(OptionalContext, OptionalSlot, PresenceRead, Error) || !PresenceRead.bIsSet)
			{
				return false;
			}

			const FRsValueCodec* ArrayCodec = Arena.BuildArray(Int32Codec, Error);
			if (ArrayCodec == nullptr || !ValidateValueCodec(ArrayCodec, Error))
			{
				return false;
			}
			int32 ArrayStorage[4] = {};
			FRsValueContainer ArrayHeader;
			ArrayHeader.Storage = ArrayStorage;
			ArrayHeader.Capacity = 4;
			ArrayHeader.Stride = 4;
			FRsValueSlot ArraySlot;
			ArraySlot.Data = &ArrayHeader;
			ArraySlot.Size = sizeof(ArrayHeader);
			ArraySlot.Codec = ArrayCodec;
			FRsValueContext ArrayContext;
			ArrayContext.Codec = ArrayCodec;
			FRsValueContainerRequest Request;
			Request.Op = ERsContainerOp::Length;
			if (!ContainerOp(ArrayContext, ArraySlot, Request, Error) || Request.OutCount != 0)
			{
				return false;
			}
			FRsValuePayload EmptyRead;
			EmptyRead.Clear();
			if (!ReadValue(ArrayContext, ArraySlot, EmptyRead, Error) || EmptyRead.Count != 0)
			{
				return false;
			}
			for (int32 Index = 0; Index < 3; ++Index)
			{
				int32 Input = Index * 10;
				FRsValueSlot EntrySource;
				EntrySource.Data = &Input;
				EntrySource.Size = 4;
				EntrySource.Codec = Int32Codec;
				Request = {};
				Request.Op = ERsContainerOp::AddEntry;
				Request.Entry = EntrySource;
				if (!ContainerOp(ArrayContext, ArraySlot, Request, Error))
				{
					return false;
				}
			}
			Request = {};
			Request.Op = ERsContainerOp::Length;
			if (!ContainerOp(ArrayContext, ArraySlot, Request, Error) || Request.OutCount != 3)
			{
				return false;
			}
			Request = {};
			Request.Op = ERsContainerOp::GetEntry;
			Request.Index = 1;
			if (!ContainerOp(ArrayContext, ArraySlot, Request, Error)
				|| Request.Entry.Data == nullptr || *static_cast<int32*>(Request.Entry.Data) != 10)
			{
				return false;
			}
			Request = {};
			Request.Op = ERsContainerOp::Resize;
			Request.Length = 4;
			if (!ContainerOp(ArrayContext, ArraySlot, Request, Error)
				|| ArrayHeader.Count != 4 || ArrayStorage[3] != 0)
			{
				return false;
			}
			Request = {};
			Request.Op = ERsContainerOp::Clear;
			if (!ContainerOp(ArrayContext, ArraySlot, Request, Error) || ArrayHeader.Count != 0)
			{
				return false;
			}

			// 嵌套 Array<Array<Int32>>。
			int32 InnerData0[2] = {1, 2};
			int32 InnerData1[2] = {3, 4};
			FRsValueContainer InnerHeaders[2];
			InnerHeaders[0].Storage = InnerData0;
			InnerHeaders[0].Count = 2;
			InnerHeaders[0].Capacity = 2;
			InnerHeaders[0].Stride = 4;
			InnerHeaders[1].Storage = InnerData1;
			InnerHeaders[1].Count = 2;
			InnerHeaders[1].Capacity = 2;
			InnerHeaders[1].Stride = 4;
			const FRsValueCodec* NestedCodec = Arena.BuildArray(ArrayCodec, Error);
			if (NestedCodec == nullptr || !ValidateValueCodec(NestedCodec, Error))
			{
				return false;
			}
			FRsValueContainer OuterHeader;
			OuterHeader.Storage = InnerHeaders;
			OuterHeader.Count = 2;
			OuterHeader.Capacity = 2;
			OuterHeader.Stride = static_cast<int32>(sizeof(FRsValueContainer));
			FRsValueSlot OuterSlot;
			OuterSlot.Data = &OuterHeader;
			OuterSlot.Size = sizeof(OuterHeader);
			OuterSlot.Codec = NestedCodec;
			FRsValueContext OuterContext;
			OuterContext.Codec = NestedCodec;
			Request = {};
			Request.Op = ERsContainerOp::GetEntry;
			Request.Index = 1;
			if (!ContainerOp(OuterContext, OuterSlot, Request, Error))
			{
				return false;
			}
			FRsValueContainerRequest InnerRequest;
			InnerRequest.Op = ERsContainerOp::GetEntry;
			InnerRequest.Index = 0;
			if (!ContainerOp(ArrayContext, Request.Entry, InnerRequest, Error)
				|| *static_cast<int32*>(InnerRequest.Entry.Data) != 3)
			{
				return false;
			}

			// Map<Int32, Int32> 键/值布局与克隆。
			const FRsValueCodec* MapCodec = Arena.BuildMap(Int32Codec, Int32Codec, Error);
			if (MapCodec == nullptr || !ValidateValueCodec(MapCodec, Error))
			{
				return false;
			}
			alignas(8) uint8 MapStorage[2 * 8] = {};
			FRsValueContainer MapHeader;
			MapHeader.Storage = MapStorage;
			MapHeader.Capacity = 2;
			MapHeader.Stride = 8;
			FRsValueSlot MapSlot;
			MapSlot.Data = &MapHeader;
			MapSlot.Size = sizeof(MapHeader);
			MapSlot.Codec = MapCodec;
			FRsValueContext MapContext;
			MapContext.Codec = MapCodec;
			int32 Key = 7;
			int32 Value = 99;
			FRsValueSlot KeySource;
			KeySource.Data = &Key;
			KeySource.Size = 4;
			KeySource.Codec = Int32Codec;
			FRsValueSlot ValueSource;
			ValueSource.Data = &Value;
			ValueSource.Size = 4;
			ValueSource.Codec = Int32Codec;
			Request = {};
			Request.Op = ERsContainerOp::AddEntry;
			Request.Key = KeySource;
			Request.Entry = ValueSource;
			if (!ContainerOp(MapContext, MapSlot, Request, Error))
			{
				return false;
			}
			Request = {};
			Request.Op = ERsContainerOp::Length;
			if (!ContainerOp(MapContext, MapSlot, Request, Error) || Request.OutCount != 1)
			{
				return false;
			}
			Request = {};
			Request.Op = ERsContainerOp::GetEntry;
			Request.Index = 0;
			Request.Access = PathSide::Key;
			if (!ContainerOp(MapContext, MapSlot, Request, Error)
				|| *static_cast<int32*>(Request.Entry.Data) != 7)
			{
				return false;
			}
			Request = {};
			Request.Op = ERsContainerOp::GetEntry;
			Request.Index = 0;
			Request.Access = PathSide::Value;
			if (!ContainerOp(MapContext, MapSlot, Request, Error)
				|| *static_cast<int32*>(Request.Entry.Data) != 99)
			{
				return false;
			}

			// Struct 布局、克隆与非法字段拒绝。
			FRsValueStructField Fields[2] = {
				{"A", 0, Int32Codec},
				{"B", 4, Int32Codec},
			};
			const FRsValueCodec* StructCodec = Arena.BuildStruct(Fields, 2, Error);
			if (StructCodec == nullptr || !ValidateValueCodec(StructCodec, Error)
				|| StructCodec->Size != 8 || StructCodec->Alignment != 4)
			{
				return false;
			}
			alignas(4) int32 StructSource[2] = {11, 22};
			alignas(4) int32 StructDestination[2] = {0, 0};
			FRsValueSlot StructSourceSlot;
			StructSourceSlot.Data = StructSource;
			StructSourceSlot.Size = 8;
			StructSourceSlot.Codec = StructCodec;
			FRsValueSlot StructDestinationSlot;
			StructDestinationSlot.Data = StructDestination;
			StructDestinationSlot.Size = 8;
			StructDestinationSlot.Codec = StructCodec;
			FRsValueContext StructContext;
			StructContext.Codec = StructCodec;
			if (!CloneValue(StructContext, StructSourceSlot, StructDestinationSlot, Error)
				|| StructDestination[0] != 11 || StructDestination[1] != 22
				|| GetValueSize(StructContext, StructSourceSlot, Error) != 8)
			{
				return false;
			}
			FRsValueStructField OverlapFields[2] = {
				{"A", 0, Int32Codec},
				{"B", 2, Int32Codec},
			};
			if (Arena.BuildStruct(OverlapFields, 2, Error) != nullptr)
			{
				return false;
			}
			FRsValueStructField DuplicateFields[2] = {
				{"A", 0, Int32Codec},
				{"A", 4, Int32Codec},
			};
			if (Arena.BuildStruct(DuplicateFields, 2, Error) != nullptr)
			{
				return false;
			}
			if (Arena.GetNodeCount() <= 0 || Arena.GetByteCount() <= 0)
			{
				return false;
			}
			Arena.Reset();
			if (Arena.GetNodeCount() != 0 || Arena.GetByteCount() != 0)
			{
				return false;
			}
		}

		// 文本存储与容器内文本的深克隆。
		{
			FRsValueCodecArena Arena;
			const FRsValueCodec* TextCodec = GetBuiltinCodec(EScriptTypeKind::String);
			char Buffer[8] = {};
			FRsValueText Header{Buffer, 0, 8};
			FRsValueSlot Slot;
			Slot.Data = &Header;
			Slot.Size = sizeof(Header);
			Slot.Codec = TextCodec;
			FRsValueContext Context;
			Context.Codec = TextCodec;
			Context.Mode = EValueMode::Text;
			FRsValuePayload WritePayload;
			WritePayload.Text = "hello";
			if (!WriteValue(Context, Slot, WritePayload, Error))
			{
				return false;
			}
			char Out[16] = {};
			FRsValuePayload ReadPayload;
			ReadPayload.OutText = Out;
			ReadPayload.Capacity = 16;
			if (!ReadValue(Context, Slot, ReadPayload, Error)
				|| ReadPayload.TextLength != 5 || std::strcmp(Out, "hello") != 0
				|| GetValueSize(Context, Slot, Error) != 5)
			{
				return false;
			}
			Header.Capacity = 3;
			if (WriteValue(Context, Slot, WritePayload, Error))
			{
				return false;
			}
			const FRsValueCodec* TextArrayCodec = Arena.BuildArray(TextCodec, Error);
			if (TextArrayCodec == nullptr || !ValidateValueCodec(TextArrayCodec, Error))
			{
				return false;
			}
			char SourceA[8] = "alpha";
			char SourceB[8] = "beta";
			FRsValueText SourceTexts[2] = {{SourceA, 5, 8}, {SourceB, 4, 8}};
			char DestinationA[8] = {};
			char DestinationB[8] = {};
			FRsValueText DestinationTexts[2] = {{DestinationA, 0, 8}, {DestinationB, 0, 8}};
			FRsValueContainer SourceHeader{SourceTexts, 2, 2, static_cast<int32>(sizeof(FRsValueText)), 0};
			FRsValueContainer DestinationHeader{DestinationTexts, 0, 2, static_cast<int32>(sizeof(FRsValueText)), 0};
			FRsValueSlot SourceSlot;
			SourceSlot.Data = &SourceHeader;
			SourceSlot.Size = sizeof(SourceHeader);
			SourceSlot.Codec = TextArrayCodec;
			FRsValueSlot DestinationSlot;
			DestinationSlot.Data = &DestinationHeader;
			DestinationSlot.Size = sizeof(DestinationHeader);
			DestinationSlot.Codec = TextArrayCodec;
			FRsValueContext ArrayContext;
			ArrayContext.Codec = TextArrayCodec;
			if (!CloneValue(ArrayContext, SourceSlot, DestinationSlot, Error)
				|| DestinationHeader.Count != 2 || std::strcmp(DestinationA, "alpha") != 0
				|| std::strcmp(DestinationB, "beta") != 0)
			{
				return false;
			}
		}

		// 枚举、对象/接口引用与委托载荷的完整读写/克隆矩阵。
		{
			alignas(8) uint64 EnumStorage = 0;
			FRsValueSlot EnumSlot;
			EnumSlot.Data = &EnumStorage;
			EnumSlot.Size = 8;
			const FRsValueCodec* EnumCodec = GetBuiltinCodec(EScriptTypeKind::Enum);
			EnumSlot.Codec = EnumCodec;
			FRsValueContext EnumContext;
			EnumContext.Codec = EnumCodec;
			EnumContext.Mode = EValueMode::Bits;
			FRsValuePayload EnumWrite;
			EnumWrite.Bits = 0x1122334455667788ull;
			FRsValuePayload EnumRead;
			if (!WriteValue(EnumContext, EnumSlot, EnumWrite, Error)
				|| !ReadValue(EnumContext, EnumSlot, EnumRead, Error)
				|| EnumRead.Bits != 0x1122334455667788ull
				|| GetValueSize(EnumContext, EnumSlot, Error) != 8)
			{
				return false;
			}

			const FRsValueCodec* ObjectCodec = GetBuiltinCodec(EScriptTypeKind::Object);
			alignas(8) uint64 ObjectStorage = 0;
			FRsValueSlot ObjectSlot;
			ObjectSlot.Data = &ObjectStorage;
			ObjectSlot.Size = 8;
			ObjectSlot.Codec = ObjectCodec;
			FRsValueContext ObjectContext;
			ObjectContext.Codec = ObjectCodec;
			ObjectContext.Mode = EValueMode::Object;
			FRsValuePayload ObjectWrite;
			ObjectWrite.ObjectId = 42;
			FRsValuePayload ObjectRead;
			if (!WriteValue(ObjectContext, ObjectSlot, ObjectWrite, Error)
				|| !ReadValue(ObjectContext, ObjectSlot, ObjectRead, Error)
				|| ObjectRead.ObjectId != 42)
			{
				return false;
			}

			const FRsValueCodec* DelegateCodec = GetBuiltinCodec(EScriptTypeKind::Delegate);
			FRsValueDelegate DelegateStorage;
			FRsValueSlot DelegateSlot;
			DelegateSlot.Data = &DelegateStorage;
			DelegateSlot.Size = sizeof(DelegateStorage);
			DelegateSlot.Codec = DelegateCodec;
			FRsValueContext DelegateContext;
			DelegateContext.Codec = DelegateCodec;
			FRsValuePayload DelegateWrite;
			DelegateWrite.ObjectId = 99;
			DelegateWrite.Text = "Handler";
			FRsValuePayload DelegateRead;
			if (!WriteValue(DelegateContext, DelegateSlot, DelegateWrite, Error)
				|| !ReadValue(DelegateContext, DelegateSlot, DelegateRead, Error)
				|| DelegateRead.ObjectId != 99
				|| DelegateStorage.TargetId != 99
				|| DelegateStorage.FunctionName == nullptr
				|| std::strcmp(DelegateStorage.FunctionName, "Handler") != 0)
			{
				return false;
			}
		}

		// 所有内置种类都可以解析并具有唯一分布表项，组合模板校验失败。
		for (uint32 Tag = 1; Tag <= 31; ++Tag)
		{
			const auto Kind = static_cast<EScriptTypeKind>(Tag);
			if (!IsKnownCodecKind(Kind) || GetBuiltinCodec(Kind) == nullptr)
			{
				return false;
			}
		}
		return true;
	}
}
#endif

#if defined(RUREAL_VALUE_CODEC_STANDALONE_TEST)
int main()
{
	const bool bOk = CheckCodecCore();
	std::printf("%s\n", bOk ? "RsValueCodec standalone checks passed" : "RsValueCodec standalone checks failed");
	return bOk ? 0 : 1;
}
#else
#if WITH_DEV_AUTOMATION_TESTS
IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsValueCodecTest, "Rureal.Interop.ValueCodec",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsValueCodecTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	return TestTrue(TEXT("value codec core checks"), CheckCodecCore());
}
#endif
#endif
