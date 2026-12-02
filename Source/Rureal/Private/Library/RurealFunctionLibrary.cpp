#include "Library/RurealFunctionLibrary.h"

int32 URurealFunctionLibrary::SumIntArray(const TArray<int32>& Values)
{
	int32 Sum = 0;
	for (const int32 Value : Values)
	{
		Sum += Value;
	}
	return Sum;
}

void URurealFunctionLibrary::AppendIntArray(TArray<int32>& Values, int32 Value)
{
	Values.Add(Value);
}

int32 URurealFunctionLibrary::SumIntMap(const TMap<int32, int32>& Values)
{
	int32 Sum = 0;
	for (const TPair<int32, int32>& Pair : Values)
	{
		Sum += Pair.Value;
	}
	return Sum;
}

void URurealFunctionLibrary::InsertIntMap(TMap<int32, int32>& Values, int32 Key, int32 Value)
{
	Values.Add(Key, Value);
}

int32 URurealFunctionLibrary::SumIntSet(const TSet<int32>& Values)
{
	int32 Sum = 0;
	for (const int32 Value : Values)
	{
		Sum += Value;
	}
	return Sum;
}

void URurealFunctionLibrary::InsertIntSet(TSet<int32>& Values, int32 Value)
{
	Values.Add(Value);
}

TArray<int32> URurealFunctionLibrary::MakeIntArray()
{
	return {1, 2, 3};
}

TMap<int32, int32> URurealFunctionLibrary::MakeIntMap()
{
	return {{1, 10}, {2, 20}};
}

TSet<int32> URurealFunctionLibrary::MakeIntSet()
{
	return {1, 2, 3};
}

FUtf8String URurealFunctionLibrary::EchoUtf8(const FUtf8String& Value)
{
	return Value;
}
