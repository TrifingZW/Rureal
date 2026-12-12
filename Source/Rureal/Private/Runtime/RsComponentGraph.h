#pragma once

#include "CoreMinimal.h"

class UBlueprint;
class URsClass;

namespace Rureal::Interop
{
	struct FRsScriptClassDescriptor;
}

namespace Rureal::Internal
{
	/**
	 * Compile the default components of a script class after AddCppProperty and before CDO creation.
	 * The descriptor has passed the host's ABI/table checks. No borrowed pointers survive this call.
	 * The caller owns class publication and must discard the unpublished class on failure.
	 */
	bool BuildComponentGraph(URsClass& Class, UBlueprint* Blueprint,
		const Interop::FRsScriptClassDescriptor& Descriptor, FString& OutError);

	/** Refuse publication if the native constructor did not actually create the requested subobject class. */
	bool CheckComponentDefaults(const URsClass& Class, UObject* DefaultObject, FString& OutError);

	/**
	 * Repoint default-object object properties at this class's own override subobjects.
	 * CDO property initialization copies inherited native slots from the parent CDO, so the
	 * constructor-created subobjects exist but the reflected property values do not reference them.
	 */
	bool RepointNativeComponentDefaults(const URsClass& Class, UObject& DefaultObject, FString& OutError);
}
