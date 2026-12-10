// Shared by the native registry and rureal-core/build.rs. No include guard.
// The V1 keys are frozen: an incompatible contract needs a new version/key.
// These are optional operations. Rust requires CREATE, RELEASE, and SLOT_WIDTH together.
RUREAL_FORWARD_FRAME_BINDER(Bind_UReflection, c64)

// Borrowed live function and NUL-terminated UTF-8 names. Count -1 queries only the shape;
// Names may be null when Count <= 0. Out is caller-owned i32[3 + max(Count, 0)],
// containing size, alignment, return offset (-1 if absent), and parameter offsets.
// Return 0 on success, -1 for invalid arguments, -2 for an invalid frame plan,
// or -3 for a parameter mismatch. Failure leaves Out untouched.
RUREAL_FORWARD_FRAME(DESCRIBE, DescribeCallFrame, DescribeCallFrameV1, DescribeCallFrameV1_i32_ptr_utf8ptrarray_i32_i32ptr_c64, i32, ptr, utf8ptrarray, i32, i32ptr)

// Borrowed live function; size/alignment must match the plan. On success the host
// returns initialized frame storage and writes a nonzero ID to the required OutId.
// A null return indicates failure (OutId is zeroed if non-null). Rust may only
// use the storage while the frame is live; it must never free the pointer itself.
RUREAL_FORWARD_FRAME(CREATE, CreateOwnedCallFrame, CreateOwnedCallFrameV1, CreateOwnedCallFrameV1_ptr_ptr_i32_i32_u64ptr_c64, ptr, ptr, i32, i32, u64ptr)

// Release the host allocation by its ID on the game thread. No pointer is passed
// back to the allocator; a retired or unknown ID does not release another frame.
RUREAL_FORWARD_FRAME(RELEASE, ReleaseOwnedCallFrame, ReleaseOwnedCallFrameV1, ReleaseOwnedCallFrameV1_void_u64_c64, void, u64)

// Game-thread snapshot for an idle frame, including frames with no slots. Id,
// Params and Function must identify the same registered frame; the input pointers
// are compared only, never dereferenced. This does not pin or invoke the frame.
// Return 1 on success or a negative RUREAL_FORWARD_FRAME_FAILURE code. GC and
// pending incremental reachability use Invalidating; a wrong function uses FunctionStale.
RUREAL_FORWARD_FRAME(LIVE, OwnedCallFrameLive, OwnedCallFrameLiveV1, OwnedCallFrameLiveV1_i32_u64_ptr_ptr_c64, i32, u64, ptr, ptr)

// The slot kinds are frozen for the V1 queries. Enum slots use their detached
// integer backing kind. Object/Class identify slots for OBJECT_KIND only; the
// SLOT_WIDTH codec never returns them, and structs use STRUCT_WIDTH instead.
RUREAL_FORWARD_FRAME_SLOT_KIND(I8, 1)
RUREAL_FORWARD_FRAME_SLOT_KIND(U8, 2)
RUREAL_FORWARD_FRAME_SLOT_KIND(I16, 3)
RUREAL_FORWARD_FRAME_SLOT_KIND(U16, 4)
RUREAL_FORWARD_FRAME_SLOT_KIND(I32, 5)
RUREAL_FORWARD_FRAME_SLOT_KIND(U32, 6)
RUREAL_FORWARD_FRAME_SLOT_KIND(I64, 7)
RUREAL_FORWARD_FRAME_SLOT_KIND(U64, 8)
RUREAL_FORWARD_FRAME_SLOT_KIND(F32, 9)
RUREAL_FORWARD_FRAME_SLOT_KIND(F64, 10)
RUREAL_FORWARD_FRAME_SLOT_KIND(Bool, 11)
// Bitfield bool shares one byte with neighbouring fields; access goes through FBoolProperty.
RUREAL_FORWARD_FRAME_SLOT_KIND(BoolBitfield, 17)
RUREAL_FORWARD_FRAME_SLOT_KIND(Interface, 18)
RUREAL_FORWARD_FRAME_SLOT_KIND(String, 12)
RUREAL_FORWARD_FRAME_SLOT_KIND(Utf8String, 13)
RUREAL_FORWARD_FRAME_SLOT_KIND(Name, 14)
// Object slots reuse the same frozen ID space; scalar codecs never return them.
RUREAL_FORWARD_FRAME_SLOT_KIND(Object, 15)
RUREAL_FORWARD_FRAME_SLOT_KIND(Class, 16)

// Game-thread query for the live, idle frame identified by Id and Params.
// Return the exact codec width at Offset for Kind on success. On rejection return a
// negative RUREAL_FORWARD_FRAME_FAILURE code; legacy hosts return 0. Rust rejects any
// non-positive result. Params is compared to the registered address, never dereferenced.
RUREAL_FORWARD_FRAME(SLOT_WIDTH, OwnedCallFrameSlotWidth, OwnedCallFrameSlotWidthV1, OwnedCallFrameSlotWidthV1_i32_u64_ptr_i32_i32_c64, i32, u64, ptr, i32, i32)

// Verify the container and leaf types of a live, idle frame. Index -1 selects
// the return slot; nonnegative indices exclude it. Kind, First and Second are
// script type tags. First is the map key or sequence element; Second is the map
// value (zero otherwise). Return 1 on match, 0 on rejection.
RUREAL_FORWARD_FRAME(CONTAINER_MATCH, OwnedCallFrameContainerMatch, OwnedCallFrameContainerMatchV1, OwnedCallFrameContainerMatchV1_i32_u64_ptr_i32_i32_i32_i32_c64, i32, u64, ptr, i32, i32, i32, i32)

// Game-thread query for a verified plain-old-data struct slot. StructPath is the
// full reflected path and Size is the Rust mirror size. Return Size only when the
// live idle slot at Offset is exactly that struct; otherwise return a negative
// RUREAL_FORWARD_FRAME_FAILURE code (legacy hosts return 0).
RUREAL_FORWARD_FRAME(STRUCT_WIDTH, OwnedCallFrameStructWidth, OwnedCallFrameStructWidthV1, OwnedCallFrameStructWidthV1_i32_u64_ptr_i32_utf8_i32_c64, i32, u64, ptr, i32, utf8, i32)

// Game-thread classification of an idle frame slot at Offset. RequestedKind 0 asks
// for the actual kind; a mismatched request returns a negative failure code. Only
// plain object (15) and class (16) slots are admitted; interface, weak, lazy and
// soft slots return a negative failure code. Legacy hosts return 0.
RUREAL_FORWARD_FRAME(OBJECT_KIND, OwnedCallFrameObjectKind, OwnedCallFrameObjectKindV1, OwnedCallFrameObjectKindV1_i32_u64_ptr_i32_i32_c64, i32, u64, ptr, i32, i32)

// Negative reasons returned by the V1 queries above. Success values remain
// positive; 0 is the legacy "rejected without a reason" result. Both sides treat
// every non-positive result as rejection, so adding reasons stays additive.
RUREAL_FORWARD_FRAME_FAILURE(NotGameThread, -1)
RUREAL_FORWARD_FRAME_FAILURE(FramesDisabled, -2)
RUREAL_FORWARD_FRAME_FAILURE(Invalidating, -3)
RUREAL_FORWARD_FRAME_FAILURE(BadOffset, -4)
RUREAL_FORWARD_FRAME_FAILURE(UnknownId, -5)
RUREAL_FORWARD_FRAME_FAILURE(AddressMismatch, -6)
RUREAL_FORWARD_FRAME_FAILURE(Retired, -7)
RUREAL_FORWARD_FRAME_FAILURE(Invoking, -8)
RUREAL_FORWARD_FRAME_FAILURE(FunctionStale, -9)
RUREAL_FORWARD_FRAME_FAILURE(NoSlot, -10)
RUREAL_FORWARD_FRAME_FAILURE(ScalarKind, -11)
RUREAL_FORWARD_FRAME_FAILURE(ArrayDim, -12)
RUREAL_FORWARD_FRAME_FAILURE(StructNotStruct, -13)
RUREAL_FORWARD_FRAME_FAILURE(StructSize, -14)
RUREAL_FORWARD_FRAME_FAILURE(StructPath, -15)
RUREAL_FORWARD_FRAME_FAILURE(ObjectKind, -16)
RUREAL_FORWARD_FRAME_FAILURE(BadArgument, -17)
