#include "Types/RsDelegateTest.h"

void URsDelegateTestListener::OnTest(int32 Value)
{
	++Count;
	LastValue = Value;
}
