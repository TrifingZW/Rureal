#pragma once

#include "CoreMinimal.h"
#include "Interop/RsInterop.h"
#include "Interop/RsValueCodec.h"
#include "RsKeyedBinding.h"

#if WITH_DEV_AUTOMATION_TESTS

class UFunction;

namespace Bind_RsScript
{
	RUREAL_API bool ReplacePathValue(uint64 ObjectId, const Rureal::Interop::FRsScriptAccessPath* Path, const Rureal::Interop::FRsPropertyValueNode* Nodes, int32 NodeCount);
	RUREAL_API bool ValueCodecFrameCellRead(
		uint8* Params,
		void* FunctionPtr,
		uint8* ReturnAddress,
		uint32 Target,
		int32 ParamIndex,
		int32 EntryIndex,
		uint32 Access,
		uint32 Kind,
		uint32 Mode,
		Rureal::Interop::ValueCodec::FRsValuePayload* Out,
		Rureal::Interop::ValueCodec::FRsValueError* Error);
	RUREAL_API bool ValueCodecFrameCellWrite(
		uint8* Params,
		void* FunctionPtr,
		uint8* ReturnAddress,
		uint32 Target,
		int32 ParamIndex,
		int32 EntryIndex,
		uint32 Access,
		uint32 Kind,
		uint32 Mode,
		const Rureal::Interop::ValueCodec::FRsValuePayload* Value,
		Rureal::Interop::ValueCodec::FRsValueError* Error);
	RUREAL_API bool ValueCodecFrameContainerOp(
		uint8* Params,
		void* FunctionPtr,
		uint8* ReturnAddress,
		uint32 Target,
		int32 ParamIndex,
		uint32 Op,
		uint32 Access,
		int32 Length,
		const Rureal::Interop::FRsScriptValue* Key,
		const Rureal::Interop::FRsScriptValue* Value,
		int32* OutCount,
		Rureal::Interop::ValueCodec::FRsValueError* Error);
	RUREAL_API bool ValueCodecFrameElementSchema(
		void* FunctionPtr,
		int32 ParamIndex,
		uint32 Kind,
		uint32 Access,
		bool bOptional,
		uint32 Mode,
		Rureal::Interop::ValueCodec::FRsValueError* Error);
	RUREAL_API bool ValueCodecReflectionPathContainerOp(
		uint64 ObjectId,
		const Rureal::Interop::FRsScriptAccessPath* Path,
		uint32 Op,
		int32 Length,
		const Rureal::Interop::FRsScriptTypeDescriptor* Expected,
		Rureal::Interop::ValueCodec::FRsValuePayload* Out,
		Rureal::Interop::ValueCodec::FRsValueError* Error);
}

namespace Bind_RsScript::NativeDelegates
{
	RUREAL_API bool ValueCodecReflectionDelegateOp(
		uint64 OwnerId,
		const ANSICHAR* PropertyName,
		uint32 Op,
		uint64 TargetId,
		const ANSICHAR* FunctionName,
		uint8* Params,
		void** OutFunction,
		Rureal::Interop::ValueCodec::FRsValueError* Error);
}

namespace Bind_UReflection
{
	RUREAL_API int32 DescribeCallFrameV1(const void* Function, const ANSICHAR* const* Names, int32 Count, int32* Out);
	RUREAL_API void* CreateOwnedCallFrameV1(const void* Function, int32 Size, int32 Alignment, uint64* OutId);
	RUREAL_API void ReleaseOwnedCallFrameV1(uint64 Id);
	RUREAL_API int32 OwnedCallFrameContainerMatchV1(uint64 Id, const void* Params, int32 Index, int32 Kind, int32 First, int32 Second);
	RUREAL_API bool InvokeRpc(UObject* Context, UFunction* Function, uint8* Params, uint8* ReturnAddress);
	RUREAL_API bool IsOwnedCallFrameBusy();
}

namespace Bind_UReflection::OwnedFrameTestSupport
{
	RUREAL_API bool TestBuildCallFramePlan(UFunction* Function, int32& OutSize, int32& OutAlignment, int32& OutParamCount);
	RUREAL_API uint8* TestCreateOwnedCallFrame(const void* Function, int32 Size, int32 Alignment, uint64* OutId);
	RUREAL_API void TestReleaseOwnedCallFrame(uint64 Id);
	RUREAL_API bool TestInvokeRpc(UObject* Context, UFunction* Function, uint8* Params);
	RUREAL_API uint64 TestGetDestroyedOwnedStringSlots();
	RUREAL_API bool TestOwnedFramesContains(uint64 Id);
	RUREAL_API void TestBumpReflectionGeneration();
}

// Test-only adapters over the generic ValueCodec cell primitives. They preserve the
// legacy test call shapes while the host exports and registrations only expose the
// generic ValueCodec* bindings.
namespace RurealBindTestSupport
{
	using Rureal::Interop::FRsScriptAccessPath;
	using Rureal::Interop::FRsScriptTypeDescriptor;
	using Rureal::Interop::FRsScriptValue;
	using Rureal::Interop::ValueCodec::FRsValueError;
	using Rureal::Interop::ValueCodec::FRsValuePayload;

	constexpr uint32 TargetParam = 0;
	constexpr uint32 TargetReturn = 1;
	constexpr uint32 TargetParamByOffset = 2;
	constexpr uint32 AccessArray = 0;
	constexpr uint32 AccessMapKey = 1;
	constexpr uint32 AccessMapValue = 2;
	constexpr uint32 AccessSet = 3;
	constexpr uint32 AccessTop = 4;
	constexpr uint32 ModeNumber = 1;
	constexpr uint32 ModeBits = 2;
	constexpr uint32 ModeText = 3;
	constexpr uint32 ModeObject = 4;
	constexpr uint32 ModePresence = 7;
	constexpr uint32 ModeOptionalBits = 16;
	constexpr uint32 ModeOptionalScalar = 17;
	constexpr uint32 ModeOptionalEnum = 18;
	constexpr uint32 ModeOptionalObject = 19;
	constexpr uint32 ModeOptionalText = 20;
	constexpr uint32 ModeElementBitsV1 = 21;
	constexpr uint32 ModeExactBits = 22;
	constexpr uint32 ModeElementObjectPlain = 23;
	constexpr uint32 ModeElementObjectOptional = 24;
	constexpr uint32 ModeElementText = 25;
	constexpr uint32 ModeTopEnum = 26;
	constexpr uint32 ModeOptionalPresenceUnchecked = 28;
	constexpr uint32 SchemaScalar = 0;
	constexpr uint32 SchemaText = 1;
	constexpr uint32 ContainerLength = 0;
	constexpr uint32 ContainerResize = 1;
	constexpr uint32 ContainerClear = 2;
	constexpr uint32 ContainerAddMap = 3;
	constexpr uint32 ContainerAddSet = 4;

	inline FRsValuePayload MakePayload(ANSICHAR* OutText = nullptr, int32 Capacity = 0)
	{
		FRsValuePayload Payload{};
		Payload.OutText = OutText;
		Payload.Capacity = Capacity;
		return Payload;
	}

	inline bool ReadCell(
		uint8* Params,
		void* Function,
		uint8* ReturnAddress,
		uint32 Target,
		int32 ParamIndex,
		int32 EntryIndex,
		uint32 Access,
		uint32 Kind,
		uint32 Mode,
		FRsValuePayload& Payload)
	{
		FRsValueError Error{};
		return Bind_RsScript::ValueCodecFrameCellRead(
			Params, Function, ReturnAddress, Target, ParamIndex, EntryIndex, Access, Kind, Mode,
			&Payload, &Error);
	}

	inline bool WriteCell(
		uint8* Params,
		void* Function,
		uint8* ReturnAddress,
		uint32 Target,
		int32 ParamIndex,
		int32 EntryIndex,
		uint32 Access,
		uint32 Kind,
		uint32 Mode,
		const FRsValuePayload& Payload)
	{
		FRsValueError Error{};
		return Bind_RsScript::ValueCodecFrameCellWrite(
			Params, Function, ReturnAddress, Target, ParamIndex, EntryIndex, Access, Kind, Mode,
			&Payload, &Error);
	}

	inline bool ContainerOp(
		uint8* Params,
		void* Function,
		uint8* ReturnAddress,
		uint32 Target,
		int32 ParamIndex,
		uint32 Op,
		uint32 Access,
		int32 Length,
		const FRsScriptValue* Key,
		const FRsScriptValue* Value,
		int32& Count)
	{
		FRsValueError Error{};
		return Bind_RsScript::ValueCodecFrameContainerOp(
			Params, Function, ReturnAddress, Target, ParamIndex, Op, Access, Length, Key, Value,
			&Count, &Error);
	}

	inline int32 TestGetParamOptionalStateChecked(
		uint8* Params, void* Function, int32 ParamIndex, int32 EntryIndex, uint32 Access)
	{
		FRsValuePayload Payload{};
		const bool bOk = ReadCell(
			Params, Function, nullptr, TargetParam, ParamIndex, EntryIndex, Access, 0,
			ModePresence, Payload);
		if (!bOk)
		{
			return -1;
		}
		return Payload.bIsSet ? 1 : 0;
	}

	inline int32 TestGetParamOptionalEnumChecked(
		uint8* Params, void* Function, int32 ParamIndex, uint64* OutBits)
	{
		if (OutBits == nullptr)
		{
			return -1;
		}
		FRsValuePayload Payload{};
		const bool bOk = ReadCell(
			Params, Function, nullptr, TargetParam, ParamIndex, INDEX_NONE, AccessTop, 0,
			ModeOptionalEnum, Payload);
		if (!bOk)
		{
			return -1;
		}
		if (!Payload.bIsSet)
		{
			return 0;
		}
		*OutBits = Payload.Bits;
		return 1;
	}

	inline int32 TestGetParamOptionalScalarChecked(
		uint8* Params, void* Function, int32 ParamIndex, uint32 Kind, uint64* OutBits)
	{
		if (OutBits == nullptr)
		{
			return -1;
		}
		FRsValuePayload Payload{};
		const bool bOk = ReadCell(
			Params, Function, nullptr, TargetParam, ParamIndex, INDEX_NONE, AccessTop, Kind,
			ModeOptionalScalar, Payload);
		if (!bOk)
		{
			return -1;
		}
		if (!Payload.bIsSet)
		{
			return 0;
		}
		*OutBits = Payload.Bits;
		return 1;
	}

	inline int32 TestGetParamOptionalObjectChecked(
		uint8* Params, void* Function, int32 ParamIndex, uint32 Kind, uint64* OutId)
	{
		if (OutId == nullptr)
		{
			return -1;
		}
		FRsValuePayload Payload{};
		const bool bOk = ReadCell(
			Params, Function, nullptr, TargetParam, ParamIndex, INDEX_NONE, AccessTop, Kind,
			ModeOptionalObject, Payload);
		if (!bOk)
		{
			return -1;
		}
		if (!Payload.bIsSet)
		{
			return 0;
		}
		*OutId = Payload.ObjectId;
		return 1;
	}

	inline int32 TestGetParamOptionalTextChecked(
		uint8* Params, void* Function, int32 ParamIndex, uint32 Kind, ANSICHAR* Out,
		int32 Capacity, int32* OutLength)
	{
		if (OutLength == nullptr)
		{
			return -1;
		}
		FRsValuePayload Payload = MakePayload(Out, Capacity);
		const bool bOk = ReadCell(
			Params, Function, nullptr, TargetParam, ParamIndex, INDEX_NONE, AccessTop, Kind,
			ModeOptionalText, Payload);
		if (!bOk)
		{
			return -1;
		}
		if (!Payload.bIsSet)
		{
			return 0;
		}
		*OutLength = Payload.TextLength;
		return 1;
	}

	inline int32 TestGetParamOptionalBits(
		uint8* Params, void* Function, int32 ParamIndex, uint32 Kind, uint64* OutBits)
	{
		if (OutBits == nullptr)
		{
			return -1;
		}
		FRsValuePayload Payload{};
		const bool bOk = ReadCell(
			Params, Function, nullptr, TargetParam, ParamIndex, INDEX_NONE, AccessTop, Kind,
			ModeOptionalBits, Payload);
		if (!bOk)
		{
			return -1;
		}
		if (!Payload.bIsSet)
		{
			return 0;
		}
		*OutBits = Payload.Bits;
		return 1;
	}

	inline bool TestSetParamOptionalBits(
		uint8* Params, void* Function, int32 ParamIndex, uint32 Kind, uint64 Value)
	{
		FRsValuePayload Payload{};
		Payload.Bits = Value;
		return WriteCell(
			Params, Function, nullptr, TargetParam, ParamIndex, INDEX_NONE, AccessTop, Kind,
			ModeOptionalBits, Payload);
	}

	inline bool TestSetReturnOptionalBits(
		uint8* ReturnAddress, void* Function, uint32 Kind, uint64 Value)
	{
		FRsValuePayload Payload{};
		Payload.Bits = Value;
		return WriteCell(
			nullptr, Function, ReturnAddress, TargetReturn, 0, INDEX_NONE, AccessTop, Kind,
			ModeOptionalBits, Payload);
	}

	inline double TestGetParamOptionalNumber(
		uint8* Params, void* Function, int32 ParamIndex, uint32 Kind)
	{
		FRsValuePayload Payload{};
		ReadCell(
			Params, Function, nullptr, TargetParam, ParamIndex, INDEX_NONE, AccessTop, Kind,
			ModeNumber, Payload);
		return Payload.Number;
	}

	inline bool TestSetParamOptionalNumber(
		uint8* Params, void* Function, int32 ParamIndex, uint32 Kind, double Value)
	{
		FRsValuePayload Payload{};
		Payload.Number = Value;
		return WriteCell(
			Params, Function, nullptr, TargetParam, ParamIndex, INDEX_NONE, AccessTop, Kind,
			ModeNumber, Payload);
	}

	inline int32 TestGetParamOptionalString(
		uint8* Params, void* Function, int32 ParamIndex, ANSICHAR* Out, int32 Capacity)
	{
		FRsValuePayload Payload = MakePayload(Out, Capacity);
		ReadCell(
			Params, Function, nullptr, TargetParam, ParamIndex, INDEX_NONE, AccessTop, 0,
			ModeText, Payload);
		return Payload.TextLength;
	}

	inline bool TestSetParamOptionalString(
		uint8* Params, void* Function, int32 ParamIndex, const ANSICHAR* Value)
	{
		FRsValuePayload Payload{};
		Payload.Text = Value;
		return WriteCell(
			Params, Function, nullptr, TargetParam, ParamIndex, INDEX_NONE, AccessTop, 0,
			ModeText, Payload);
	}

	inline uint64 TestGetParamOptionalObject(uint8* Params, void* Function, int32 ParamIndex)
	{
		FRsValuePayload Payload{};
		ReadCell(
			Params, Function, nullptr, TargetParam, ParamIndex, INDEX_NONE, AccessTop, 0,
			ModeObject, Payload);
		return Payload.ObjectId;
	}

	inline bool TestSetParamOptionalObject(
		uint8* Params, void* Function, int32 ParamIndex, uint64 ObjectId)
	{
		FRsValuePayload Payload{};
		Payload.ObjectId = ObjectId;
		return WriteCell(
			Params, Function, nullptr, TargetParam, ParamIndex, INDEX_NONE, AccessTop, 0,
			ModeObject, Payload);
	}

	inline bool TestClearParamOptional(uint8* Params, void* Function, int32 ParamIndex)
	{
		FRsValuePayload Payload{};
		return WriteCell(
			Params, Function, nullptr, TargetParam, ParamIndex, INDEX_NONE, AccessTop, 0,
			ModePresence, Payload);
	}

	inline bool TestClearReturnOptional(uint8* ReturnAddress, void* Function)
	{
		FRsValuePayload Payload{};
		return WriteCell(
			nullptr, Function, ReturnAddress, TargetReturn, 0, INDEX_NONE, AccessTop, 0,
			ModePresence, Payload);
	}

	inline bool TestSetReturnOptionalNumber(
		uint8* ReturnAddress, void* Function, uint32 Kind, double Value)
	{
		FRsValuePayload Payload{};
		Payload.Number = Value;
		return WriteCell(
			nullptr, Function, ReturnAddress, TargetReturn, 0, INDEX_NONE, AccessTop, Kind,
			ModeNumber, Payload);
	}

	inline bool TestSetReturnOptionalString(
		uint8* ReturnAddress, void* Function, const ANSICHAR* Value)
	{
		FRsValuePayload Payload{};
		Payload.Text = Value;
		return WriteCell(
			nullptr, Function, ReturnAddress, TargetReturn, 0, INDEX_NONE, AccessTop, 0,
			ModeText, Payload);
	}

	inline bool TestSetReturnOptionalObject(
		uint8* ReturnAddress, void* Function, uint64 ObjectId)
	{
		FRsValuePayload Payload{};
		Payload.ObjectId = ObjectId;
		return WriteCell(
			nullptr, Function, ReturnAddress, TargetReturn, 0, INDEX_NONE, AccessTop, 0,
			ModeObject, Payload);
	}

	inline bool TestIsParamOptionalSet(uint8* Params, void* Function, int32 ParamIndex)
	{
		FRsValuePayload Payload{};
		const bool bOk = ReadCell(
			Params, Function, nullptr, TargetParam, ParamIndex, INDEX_NONE, AccessTop, 0,
			ModeOptionalPresenceUnchecked, Payload);
		return bOk && Payload.bIsSet;
	}

	inline bool TestClearParamArrayOptional(
		uint8* Params, void* Function, int32 ParamIndex, int32 ElementIndex)
	{
		FRsValuePayload Payload{};
		return WriteCell(
			Params, Function, nullptr, TargetParam, ParamIndex, ElementIndex, AccessArray, 0,
			ModePresence, Payload);
	}

	inline bool TestClearParamMapValueOptional(
		uint8* Params, void* Function, int32 ParamIndex, int32 EntryIndex)
	{
		FRsValuePayload Payload{};
		return WriteCell(
			Params, Function, nullptr, TargetParam, ParamIndex, EntryIndex, AccessMapValue, 0,
			ModePresence, Payload);
	}

	inline bool TestClearParamSetElementOptional(
		uint8* Params, void* Function, int32 ParamIndex, int32 EntryIndex)
	{
		FRsValuePayload Payload{};
		return WriteCell(
			Params, Function, nullptr, TargetParam, ParamIndex, EntryIndex, AccessSet, 0,
			ModePresence, Payload);
	}

	inline int32 TestGetParamArrayLength(uint8* Params, void* Function, int32 ParamIndex)
	{
		int32 Count = 0;
		ContainerOp(Params, Function, nullptr, TargetParam, ParamIndex, ContainerLength, AccessArray,
			0, nullptr, nullptr, Count);
		return Count;
	}

	inline bool TestResizeParamArray(
		uint8* Params, void* Function, int32 ParamIndex, int32 NewLength)
	{
		int32 Count = 0;
		return ContainerOp(Params, Function, nullptr, TargetParam, ParamIndex, ContainerResize,
			AccessArray, NewLength, nullptr, nullptr, Count);
	}

	inline double TestGetParamArrayNumber(
		uint8* Params, void* Function, int32 ParamIndex, int32 ElementIndex, uint32 Kind)
	{
		FRsValuePayload Payload{};
		ReadCell(
			Params, Function, nullptr, TargetParam, ParamIndex, ElementIndex, AccessArray, Kind,
			ModeNumber, Payload);
		return Payload.Number;
	}

	inline bool TestSetParamArrayNumber(
		uint8* Params, void* Function, int32 ParamIndex, int32 ElementIndex, uint32 Kind,
		double Value)
	{
		FRsValuePayload Payload{};
		Payload.Number = Value;
		return WriteCell(
			Params, Function, nullptr, TargetParam, ParamIndex, ElementIndex, AccessArray, Kind,
			ModeNumber, Payload);
	}

	inline uint64 TestGetParamArrayBits(
		uint8* Params, void* Function, int32 ParamIndex, int32 ElementIndex, uint32 Kind)
	{
		FRsValuePayload Payload{};
		ReadCell(
			Params, Function, nullptr, TargetParam, ParamIndex, ElementIndex, AccessArray, Kind,
			ModeBits, Payload);
		return Payload.Bits;
	}

	inline bool TestSetParamArrayBits(
		uint8* Params, void* Function, int32 ParamIndex, int32 ElementIndex, uint32 Kind,
		uint64 Value)
	{
		FRsValuePayload Payload{};
		Payload.Bits = Value;
		return WriteCell(
			Params, Function, nullptr, TargetParam, ParamIndex, ElementIndex, AccessArray, Kind,
			ModeBits, Payload);
	}

	inline int32 TestGetParamArrayString(
		uint8* Params, void* Function, int32 ParamIndex, int32 ElementIndex, ANSICHAR* Out,
		int32 Capacity)
	{
		FRsValuePayload Payload = MakePayload(Out, Capacity);
		ReadCell(
			Params, Function, nullptr, TargetParam, ParamIndex, ElementIndex, AccessArray, 0,
			ModeText, Payload);
		return Payload.TextLength;
	}

	inline bool TestSetParamArrayString(
		uint8* Params, void* Function, int32 ParamIndex, int32 ElementIndex,
		const ANSICHAR* Value)
	{
		FRsValuePayload Payload{};
		Payload.Text = Value;
		return WriteCell(
			Params, Function, nullptr, TargetParam, ParamIndex, ElementIndex, AccessArray, 0,
			ModeText, Payload);
	}

	inline uint64 TestGetParamArrayObject(
		uint8* Params, void* Function, int32 ParamIndex, int32 ElementIndex)
	{
		FRsValuePayload Payload{};
		ReadCell(
			Params, Function, nullptr, TargetParam, ParamIndex, ElementIndex, AccessArray, 0,
			ModeObject, Payload);
		return Payload.ObjectId;
	}

	inline bool TestSetParamArrayObject(
		uint8* Params, void* Function, int32 ParamIndex, int32 ElementIndex, uint64 Value)
	{
		FRsValuePayload Payload{};
		Payload.ObjectId = Value;
		return WriteCell(
			Params, Function, nullptr, TargetParam, ParamIndex, ElementIndex, AccessArray, 0,
			ModeObject, Payload);
	}

	inline int32 TestGetParamMapLength(uint8* Params, void* Function, int32 ParamIndex)
	{
		int32 Count = 0;
		ContainerOp(Params, Function, nullptr, TargetParam, ParamIndex, ContainerLength, AccessMapKey,
			0, nullptr, nullptr, Count);
		return Count;
	}

	inline double GetParamMapNumber(
		uint8* Params, void* Function, int32 ParamIndex, int32 EntryIndex, uint32 Kind, bool bKey)
	{
		FRsValuePayload Payload{};
		ReadCell(
			Params, Function, nullptr, TargetParam, ParamIndex, EntryIndex,
			bKey ? AccessMapKey : AccessMapValue, Kind, ModeNumber, Payload);
		return Payload.Number;
	}

	inline double TestGetParamMapKeyNumber(
		uint8* Params, void* Function, int32 ParamIndex, int32 EntryIndex, uint32 Kind)
	{
		return GetParamMapNumber(Params, Function, ParamIndex, EntryIndex, Kind, true);
	}

	inline double TestGetParamMapValueNumber(
		uint8* Params, void* Function, int32 ParamIndex, int32 EntryIndex, uint32 Kind)
	{
		return GetParamMapNumber(Params, Function, ParamIndex, EntryIndex, Kind, false);
	}

	inline uint64 GetParamMapBits(
		uint8* Params, void* Function, int32 ParamIndex, int32 EntryIndex, uint32 Kind, bool bKey)
	{
		FRsValuePayload Payload{};
		ReadCell(
			Params, Function, nullptr, TargetParam, ParamIndex, EntryIndex,
			bKey ? AccessMapKey : AccessMapValue, Kind, ModeBits, Payload);
		return Payload.Bits;
	}

	inline uint64 TestGetParamMapKeyBits(
		uint8* Params, void* Function, int32 ParamIndex, int32 EntryIndex, uint32 Kind)
	{
		return GetParamMapBits(Params, Function, ParamIndex, EntryIndex, Kind, true);
	}

	inline uint64 TestGetParamMapValueBits(
		uint8* Params, void* Function, int32 ParamIndex, int32 EntryIndex, uint32 Kind)
	{
		return GetParamMapBits(Params, Function, ParamIndex, EntryIndex, Kind, false);
	}

	inline int32 GetParamMapString(
		uint8* Params, void* Function, int32 ParamIndex, int32 EntryIndex, ANSICHAR* Out,
		int32 Capacity, bool bKey)
	{
		FRsValuePayload Payload = MakePayload(Out, Capacity);
		ReadCell(
			Params, Function, nullptr, TargetParam, ParamIndex, EntryIndex,
			bKey ? AccessMapKey : AccessMapValue, 0, ModeText, Payload);
		return Payload.TextLength;
	}

	inline int32 TestGetParamMapKeyString(
		uint8* Params, void* Function, int32 ParamIndex, int32 EntryIndex, ANSICHAR* Out,
		int32 Capacity)
	{
		return GetParamMapString(Params, Function, ParamIndex, EntryIndex, Out, Capacity, true);
	}

	inline int32 TestGetParamMapValueString(
		uint8* Params, void* Function, int32 ParamIndex, int32 EntryIndex, ANSICHAR* Out,
		int32 Capacity)
	{
		return GetParamMapString(Params, Function, ParamIndex, EntryIndex, Out, Capacity, false);
	}

	inline uint64 GetParamMapObject(
		uint8* Params, void* Function, int32 ParamIndex, int32 EntryIndex, bool bKey)
	{
		FRsValuePayload Payload{};
		ReadCell(
			Params, Function, nullptr, TargetParam, ParamIndex, EntryIndex,
			bKey ? AccessMapKey : AccessMapValue, 0, ModeObject, Payload);
		return Payload.ObjectId;
	}

	inline uint64 TestGetParamMapKeyObject(
		uint8* Params, void* Function, int32 ParamIndex, int32 EntryIndex)
	{
		return GetParamMapObject(Params, Function, ParamIndex, EntryIndex, true);
	}

	inline uint64 TestGetParamMapValueObject(
		uint8* Params, void* Function, int32 ParamIndex, int32 EntryIndex)
	{
		return GetParamMapObject(Params, Function, ParamIndex, EntryIndex, false);
	}

	inline int32 TestGetParamSetLength(uint8* Params, void* Function, int32 ParamIndex)
	{
		int32 Count = 0;
		ContainerOp(Params, Function, nullptr, TargetParam, ParamIndex, ContainerLength, AccessSet, 0,
			nullptr, nullptr, Count);
		return Count;
	}

	inline double TestGetParamSetElementNumber(
		uint8* Params, void* Function, int32 ParamIndex, int32 EntryIndex, uint32 Kind)
	{
		FRsValuePayload Payload{};
		ReadCell(
			Params, Function, nullptr, TargetParam, ParamIndex, EntryIndex, AccessSet, Kind,
			ModeNumber, Payload);
		return Payload.Number;
	}

	inline uint64 TestGetParamSetElementBits(
		uint8* Params, void* Function, int32 ParamIndex, int32 EntryIndex, uint32 Kind)
	{
		FRsValuePayload Payload{};
		ReadCell(
			Params, Function, nullptr, TargetParam, ParamIndex, EntryIndex, AccessSet, Kind,
			ModeBits, Payload);
		return Payload.Bits;
	}

	inline int32 TestGetParamSetElementString(
		uint8* Params, void* Function, int32 ParamIndex, int32 EntryIndex, ANSICHAR* Out,
		int32 Capacity)
	{
		FRsValuePayload Payload = MakePayload(Out, Capacity);
		ReadCell(
			Params, Function, nullptr, TargetParam, ParamIndex, EntryIndex, AccessSet, 0,
			ModeText, Payload);
		return Payload.TextLength;
	}

	inline uint64 TestGetParamSetElementObject(
		uint8* Params, void* Function, int32 ParamIndex, int32 EntryIndex)
	{
		FRsValuePayload Payload{};
		ReadCell(
			Params, Function, nullptr, TargetParam, ParamIndex, EntryIndex, AccessSet, 0,
			ModeObject, Payload);
		return Payload.ObjectId;
	}

	inline bool TestClearParamMap(uint8* Params, void* Function, int32 ParamIndex)
	{
		int32 Count = 0;
		return ContainerOp(Params, Function, nullptr, TargetParam, ParamIndex, ContainerClear,
			AccessMapKey, 0, nullptr, nullptr, Count);
	}

	inline bool TestClearParamSet(uint8* Params, void* Function, int32 ParamIndex)
	{
		int32 Count = 0;
		return ContainerOp(Params, Function, nullptr, TargetParam, ParamIndex, ContainerClear,
			AccessSet, 0, nullptr, nullptr, Count);
	}

	inline bool TestAddParamMapValue(
		uint8* Params, void* Function, int32 ParamIndex, const FRsScriptValue* Key,
		const FRsScriptValue* Value)
	{
		int32 Count = 0;
		return ContainerOp(Params, Function, nullptr, TargetParam, ParamIndex, ContainerAddMap,
			AccessMapKey, 0, Key, Value, Count);
	}

	inline bool TestAddParamSetValue(
		uint8* Params, void* Function, int32 ParamIndex, const FRsScriptValue* Value)
	{
		int32 Count = 0;
		return ContainerOp(Params, Function, nullptr, TargetParam, ParamIndex, ContainerAddSet,
			AccessSet, 0, nullptr, Value, Count);
	}

	inline bool TestGetParamEnumChecked(
		uint8* Params, void* Function, int32 ParamIndex, uint64* OutBits)
	{
		if (OutBits == nullptr)
		{
			return false;
		}
		FRsValuePayload Payload{};
		const bool bOk = ReadCell(
			Params, Function, nullptr, TargetParam, ParamIndex, INDEX_NONE, AccessTop, 0,
			ModeTopEnum, Payload);
		if (bOk)
		{
			*OutBits = Payload.Bits;
		}
		return bOk;
	}

	inline bool TestSetParamEnumChecked(
		uint8* Params, void* Function, int32 ParamIndex, uint64 Value)
	{
		FRsValuePayload Payload{};
		Payload.Bits = Value;
		return WriteCell(
			Params, Function, nullptr, TargetParam, ParamIndex, INDEX_NONE, AccessTop, 0,
			ModeTopEnum, Payload);
	}

	inline bool TestSetReturnEnumChecked(
		uint8* ReturnAddress, void* Function, uint64 Value)
	{
		FRsValuePayload Payload{};
		Payload.Bits = Value;
		return WriteCell(
			nullptr, Function, ReturnAddress, TargetReturn, 0, INDEX_NONE, AccessTop, 0,
			ModeTopEnum, Payload);
	}

	inline bool TestSetParamEnumByOffset(
		uint8* Params, void* Function, int32 Offset, uint64 Value)
	{
		FRsValuePayload Payload{};
		Payload.Bits = Value;
		return WriteCell(
			Params, Function, nullptr, TargetParamByOffset, Offset, INDEX_NONE, AccessTop, 0,
			ModeTopEnum, Payload);
	}

	inline bool TestGetParamElementBitsChecked(
		uint8* Params, void* Function, int32 ParamIndex, int32 EntryIndex, uint32 Kind,
		uint32 Access, uint64* OutBits)
	{
		if (OutBits == nullptr)
		{
			return false;
		}
		FRsValuePayload Payload{};
		const bool bOk = ReadCell(
			Params, Function, nullptr, TargetParam, ParamIndex, EntryIndex, Access, Kind,
			ModeElementBitsV1, Payload);
		if (bOk)
		{
			*OutBits = Payload.Bits;
		}
		return bOk;
	}

	inline bool TestGetParamElementBitsCheckedV2(
		uint8* Params, void* Function, int32 ParamIndex, int32 EntryIndex, uint32 Kind,
		uint32 Access, uint64* OutBits)
	{
		if (OutBits == nullptr)
		{
			return false;
		}
		FRsValuePayload Payload{};
		const bool bOk = ReadCell(
			Params, Function, nullptr, TargetParam, ParamIndex, EntryIndex, Access, Kind,
			ModeExactBits, Payload);
		if (bOk)
		{
			*OutBits = Payload.Bits;
		}
		return bOk;
	}

	inline int32 TestGetParamElementObjectChecked(
		uint8* Params, void* Function, int32 ParamIndex, int32 EntryIndex, uint32 Kind,
		uint32 Access, bool bOptional, uint64* OutId)
	{
		if (OutId == nullptr)
		{
			return -1;
		}
		FRsValuePayload Payload{};
		const bool bOk = ReadCell(
			Params, Function, nullptr, TargetParam, ParamIndex, EntryIndex, Access, Kind,
			bOptional ? ModeElementObjectOptional : ModeElementObjectPlain, Payload);
		if (!bOk)
		{
			return -1;
		}
		if (!Payload.bIsSet)
		{
			return 0;
		}
		*OutId = Payload.ObjectId;
		return 1;
	}

	inline int32 TestGetParamElementTextChecked(
		uint8* Params, void* Function, int32 ParamIndex, int32 EntryIndex, uint32 Kind,
		uint32 Access, ANSICHAR* Out, int32 Capacity)
	{
		FRsValuePayload Payload = MakePayload(Out, Capacity);
		const bool bOk = ReadCell(
			Params, Function, nullptr, TargetParam, ParamIndex, EntryIndex, Access, Kind,
			ModeElementText, Payload);
		return bOk ? Payload.TextLength : -1;
	}

	inline bool TestCheckParamElementTextSchema(
		void* Function, int32 ParamIndex, uint32 Kind, uint32 Access, bool bOptional)
	{
		FRsValueError Error{};
		return Bind_RsScript::ValueCodecFrameElementSchema(
			Function, ParamIndex, Kind, Access, bOptional, SchemaText, &Error);
	}

	inline bool TestCheckParamElementScalarSchema(
		void* Function, int32 ParamIndex, uint32 Kind, uint32 Access, bool bOptional)
	{
		FRsValueError Error{};
		return Bind_RsScript::ValueCodecFrameElementSchema(
			Function, ParamIndex, Kind, Access, bOptional, SchemaScalar, &Error);
	}

	inline bool TestResizeReturnArray(uint8* ReturnAddress, void* Function, int32 Length)
	{
		int32 Count = 0;
		return ContainerOp(nullptr, Function, ReturnAddress, TargetReturn, 0, ContainerResize,
			AccessArray, Length, nullptr, nullptr, Count);
	}

	inline int32 TestGetReturnArrayLength(uint8* ReturnAddress, void* Function)
	{
		int32 Count = 0;
		ContainerOp(nullptr, Function, ReturnAddress, TargetReturn, 0, ContainerLength,
			AccessArray, 0, nullptr, nullptr, Count);
		return Count;
	}

	inline bool TestSetReturnArrayNumber(
		uint8* ReturnAddress, void* Function, int32 EntryIndex, uint32 Kind, double Value)
	{
		FRsValuePayload Payload{};
		Payload.Number = Value;
		return WriteCell(
			nullptr, Function, ReturnAddress, TargetReturn, 0, EntryIndex, AccessArray, Kind,
			ModeNumber, Payload);
	}

	inline bool TestSetReturnArrayBits(
		uint8* ReturnAddress, void* Function, int32 EntryIndex, uint32 Kind, uint64 Value)
	{
		FRsValuePayload Payload{};
		Payload.Bits = Value;
		return WriteCell(
			nullptr, Function, ReturnAddress, TargetReturn, 0, EntryIndex, AccessArray, Kind,
			ModeBits, Payload);
	}

	inline bool TestSetReturnArrayString(
		uint8* ReturnAddress, void* Function, int32 EntryIndex, const ANSICHAR* Value)
	{
		FRsValuePayload Payload{};
		Payload.Text = Value;
		return WriteCell(
			nullptr, Function, ReturnAddress, TargetReturn, 0, EntryIndex, AccessArray, 0,
			ModeText, Payload);
	}

	inline bool TestSetReturnArrayObject(
		uint8* ReturnAddress, void* Function, int32 EntryIndex, uint64 ObjectId)
	{
		FRsValuePayload Payload{};
		Payload.ObjectId = ObjectId;
		return WriteCell(
			nullptr, Function, ReturnAddress, TargetReturn, 0, EntryIndex, AccessArray, 0,
			ModeObject, Payload);
	}

	inline double TestGetReturnArrayNumber(
		uint8* ReturnAddress, void* Function, int32 EntryIndex, uint32 Kind)
	{
		FRsValuePayload Payload{};
		ReadCell(
			nullptr, Function, ReturnAddress, TargetReturn, 0, EntryIndex, AccessArray, Kind,
			ModeNumber, Payload);
		return Payload.Number;
	}

	inline uint64 TestGetReturnArrayBits(
		uint8* ReturnAddress, void* Function, int32 EntryIndex, uint32 Kind)
	{
		FRsValuePayload Payload{};
		ReadCell(
			nullptr, Function, ReturnAddress, TargetReturn, 0, EntryIndex, AccessArray, Kind,
			ModeBits, Payload);
		return Payload.Bits;
	}

	inline int32 TestGetReturnArrayString(
		uint8* ReturnAddress, void* Function, int32 EntryIndex, ANSICHAR* Out, int32 Capacity)
	{
		FRsValuePayload Payload = MakePayload(Out, Capacity);
		ReadCell(
			nullptr, Function, ReturnAddress, TargetReturn, 0, EntryIndex, AccessArray, 0,
			ModeText, Payload);
		return Payload.TextLength;
	}

	inline uint64 TestGetReturnArrayObject(
		uint8* ReturnAddress, void* Function, int32 EntryIndex)
	{
		FRsValuePayload Payload{};
		ReadCell(
			nullptr, Function, ReturnAddress, TargetReturn, 0, EntryIndex, AccessArray, 0,
			ModeObject, Payload);
		return Payload.ObjectId;
	}

	inline int32 TestGetReturnMapLength(uint8* ReturnAddress, void* Function)
	{
		int32 Count = 0;
		ContainerOp(nullptr, Function, ReturnAddress, TargetReturn, 0, ContainerLength,
			AccessMapValue, 0, nullptr, nullptr, Count);
		return Count;
	}

	inline double TestGetReturnMapNumber(
		uint8* ReturnAddress, void* Function, int32 EntryIndex, uint32 Kind, bool bKey)
	{
		FRsValuePayload Payload{};
		ReadCell(
			nullptr, Function, ReturnAddress, TargetReturn, 0, EntryIndex,
			bKey ? AccessMapKey : AccessMapValue, Kind, ModeNumber, Payload);
		return Payload.Number;
	}

	inline uint64 TestGetReturnMapBits(
		uint8* ReturnAddress, void* Function, int32 EntryIndex, uint32 Kind, bool bKey)
	{
		FRsValuePayload Payload{};
		ReadCell(
			nullptr, Function, ReturnAddress, TargetReturn, 0, EntryIndex,
			bKey ? AccessMapKey : AccessMapValue, Kind, ModeBits, Payload);
		return Payload.Bits;
	}

	inline int32 TestGetReturnMapString(
		uint8* ReturnAddress, void* Function, int32 EntryIndex, ANSICHAR* Out, int32 Capacity,
		bool bKey)
	{
		FRsValuePayload Payload = MakePayload(Out, Capacity);
		ReadCell(
			nullptr, Function, ReturnAddress, TargetReturn, 0, EntryIndex,
			bKey ? AccessMapKey : AccessMapValue, 0, ModeText, Payload);
		return Payload.TextLength;
	}

	inline uint64 TestGetReturnMapObject(
		uint8* ReturnAddress, void* Function, int32 EntryIndex, bool bKey)
	{
		FRsValuePayload Payload{};
		ReadCell(
			nullptr, Function, ReturnAddress, TargetReturn, 0, EntryIndex,
			bKey ? AccessMapKey : AccessMapValue, 0, ModeObject, Payload);
		return Payload.ObjectId;
	}

	inline bool TestClearReturnMap(uint8* ReturnAddress, void* Function)
	{
		int32 Count = 0;
		return ContainerOp(nullptr, Function, ReturnAddress, TargetReturn, 0, ContainerClear,
			AccessMapValue, 0, nullptr, nullptr, Count);
	}

	inline bool TestAddReturnMapValue(
		uint8* ReturnAddress, void* Function, const FRsScriptValue* Key,
		const FRsScriptValue* Value)
	{
		int32 Count = 0;
		return ContainerOp(nullptr, Function, ReturnAddress, TargetReturn, 0, ContainerAddMap,
			AccessMapValue, 0, Key, Value, Count);
	}

	inline int32 TestGetReturnSetLength(uint8* ReturnAddress, void* Function)
	{
		int32 Count = 0;
		ContainerOp(nullptr, Function, ReturnAddress, TargetReturn, 0, ContainerLength, AccessSet,
			0, nullptr, nullptr, Count);
		return Count;
	}

	inline double TestGetReturnSetElementNumber(
		uint8* ReturnAddress, void* Function, int32 EntryIndex, uint32 Kind)
	{
		FRsValuePayload Payload{};
		ReadCell(
			nullptr, Function, ReturnAddress, TargetReturn, 0, EntryIndex, AccessSet, Kind,
			ModeNumber, Payload);
		return Payload.Number;
	}

	inline uint64 TestGetReturnSetElementBits(
		uint8* ReturnAddress, void* Function, int32 EntryIndex, uint32 Kind)
	{
		FRsValuePayload Payload{};
		ReadCell(
			nullptr, Function, ReturnAddress, TargetReturn, 0, EntryIndex, AccessSet, Kind,
			ModeBits, Payload);
		return Payload.Bits;
	}

	inline int32 TestGetReturnSetElementString(
		uint8* ReturnAddress, void* Function, int32 EntryIndex, ANSICHAR* Out, int32 Capacity)
	{
		FRsValuePayload Payload = MakePayload(Out, Capacity);
		ReadCell(
			nullptr, Function, ReturnAddress, TargetReturn, 0, EntryIndex, AccessSet, 0,
			ModeText, Payload);
		return Payload.TextLength;
	}

	inline uint64 TestGetReturnSetElementObject(
		uint8* ReturnAddress, void* Function, int32 EntryIndex)
	{
		FRsValuePayload Payload{};
		ReadCell(
			nullptr, Function, ReturnAddress, TargetReturn, 0, EntryIndex, AccessSet, 0,
			ModeObject, Payload);
		return Payload.ObjectId;
	}

	inline bool TestClearReturnSet(uint8* ReturnAddress, void* Function)
	{
		int32 Count = 0;
		return ContainerOp(nullptr, Function, ReturnAddress, TargetReturn, 0, ContainerClear,
			AccessSet, 0, nullptr, nullptr, Count);
	}

	inline bool TestAddReturnSetValue(
		uint8* ReturnAddress, void* Function, const FRsScriptValue* Value)
	{
		int32 Count = 0;
		return ContainerOp(nullptr, Function, ReturnAddress, TargetReturn, 0, ContainerAddSet,
			AccessSet, 0, nullptr, Value, Count);
	}

	inline int32 TestGetPathContainerStateChecked(
		uint64 ObjectId, const FRsScriptAccessPath* Path,
		const FRsScriptTypeDescriptor* Expected)
	{
		FRsValuePayload Payload{};
		FRsValueError Error{};
		if (!Bind_RsScript::ValueCodecReflectionPathContainerOp(
				ObjectId, Path, 1, 0, Expected, &Payload, &Error))
		{
			return -1;
		}
		return Payload.Count;
	}

	inline UFunction* TestFindDelegate(uint64 ObjectId, const ANSICHAR* PropertyName)
	{
		void* Function = nullptr;
		FRsValueError Error{};
		Bind_RsScript::NativeDelegates::ValueCodecReflectionDelegateOp(
			ObjectId, PropertyName, 0, 0, nullptr, nullptr, &Function, &Error);
		return static_cast<UFunction*>(Function);
	}

	inline bool TestAddDelegate(
		uint64 ObjectId, const ANSICHAR* PropertyName, uint64 TargetId,
		const ANSICHAR* FunctionName)
	{
		FRsValueError Error{};
		return Bind_RsScript::NativeDelegates::ValueCodecReflectionDelegateOp(
			ObjectId, PropertyName, 1, TargetId, FunctionName, nullptr, nullptr, &Error);
	}

	inline bool TestRemoveDelegate(
		uint64 ObjectId, const ANSICHAR* PropertyName, uint64 TargetId,
		const ANSICHAR* FunctionName)
	{
		FRsValueError Error{};
		return Bind_RsScript::NativeDelegates::ValueCodecReflectionDelegateOp(
			ObjectId, PropertyName, 2, TargetId, FunctionName, nullptr, nullptr, &Error);
	}

	inline bool TestContainsDelegate(
		uint64 ObjectId, const ANSICHAR* PropertyName, uint64 TargetId,
		const ANSICHAR* FunctionName)
	{
		FRsValueError Error{};
		return Bind_RsScript::NativeDelegates::ValueCodecReflectionDelegateOp(
			ObjectId, PropertyName, 3, TargetId, FunctionName, nullptr, nullptr, &Error);
	}

	inline bool TestBroadcastDelegate(
		uint64 ObjectId, const ANSICHAR* PropertyName, uint8* Params)
	{
		FRsValueError Error{};
		return Bind_RsScript::NativeDelegates::ValueCodecReflectionDelegateOp(
			ObjectId, PropertyName, 4, 0, nullptr, Params, nullptr, &Error);
	}

	struct FKeyedDelegateApi
	{
		using FOp = bool (RUREAL_KEYED_CC *)(
			uint64, const ANSICHAR*, uint32, uint64, const ANSICHAR*, uint8*, void**,
			Rureal::Interop::ValueCodec::FRsValueError*);

		FOp Op = Resolve();

		static FOp Resolve()
		{
			return reinterpret_cast<FOp>(FRsBindsRegistry::GetBoundFunction(
				"Bind_RsScript",
				"Bind_RsScript_ValueCodecReflectionDelegateOp_v1_bool_u64_utf8_u32_u64_utf8_bytes_ptrout_valueerrorout_c64",
				GetRurealFunctionSize(static_cast<FOp>(nullptr))));
		}

		bool IsComplete() const { return Op != nullptr; }
		bool Valid() const { return Op != nullptr; }

		bool Invoke(
			uint32 InOp, uint64 OwnerId, const ANSICHAR* PropertyName, uint64 TargetId,
			const ANSICHAR* FunctionName, uint8* Params = nullptr) const
		{
			if (Op == nullptr)
			{
				return false;
			}
			Rureal::Interop::ValueCodec::FRsValueError Error{};
			return Op(OwnerId, PropertyName, InOp, TargetId, FunctionName, Params, nullptr, &Error);
		}

		bool Add(uint64 OwnerId, const ANSICHAR* PropertyName, uint64 TargetId,
			const ANSICHAR* FunctionName) const
		{
			return Invoke(1, OwnerId, PropertyName, TargetId, FunctionName);
		}

		bool Remove(uint64 OwnerId, const ANSICHAR* PropertyName, uint64 TargetId,
			const ANSICHAR* FunctionName) const
		{
			return Invoke(2, OwnerId, PropertyName, TargetId, FunctionName);
		}

		bool Contains(uint64 OwnerId, const ANSICHAR* PropertyName, uint64 TargetId,
			const ANSICHAR* FunctionName) const
		{
			return Invoke(3, OwnerId, PropertyName, TargetId, FunctionName);
		}

		bool Broadcast(uint64 OwnerId, const ANSICHAR* PropertyName, uint8* Params) const
		{
			return Invoke(4, OwnerId, PropertyName, 0, nullptr, Params);
		}
	};
}

#endif
