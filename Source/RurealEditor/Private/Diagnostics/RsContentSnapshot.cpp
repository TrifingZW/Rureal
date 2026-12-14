#include "RsContentSnapshot.h"

#include "Containers/Map.h"
#include "Containers/Set.h"
#include "Containers/StringConv.h"
#include "HAL/FileManager.h"
#include "Misc/Char.h"
#include "Misc/FileHelper.h"
#include "Misc/Guid.h"
#include "Misc/Paths.h"

#include <filesystem>

DEFINE_LOG_CATEGORY(LogRurealContentSnapshot);

namespace RurealContentSnapshot
{
	namespace
	{
		std::filesystem::path NativePath(const FString& Path)
		{
#if PLATFORM_WINDOWS
			return std::filesystem::path(*Path);
#else
			return std::filesystem::path(TCHAR_TO_UTF8(*Path));
#endif
		}

		// A catalog publication is a commit point. Reject malformed rows here as well as in
		// the collectors so a synthetic or stale input cannot replace the last good snapshot.
		bool IsCatalogTagName(const FString& Name)
		{
			if (Name.IsEmpty() || Name.StartsWith(TEXT(" ")) || Name.EndsWith(TEXT(" "))
				|| Name.StartsWith(TEXT(".")) || Name.EndsWith(TEXT(".")) || Name.Contains(TEXT(".."))
				|| Name.Equals(TEXT("None"), ESearchCase::IgnoreCase))
			{
				return false;
			}
			for (TCHAR Character : Name)
			{
				if (Character < 0x20 || (Character >= 0x7f && Character <= 0x9f))
				{
					return false;
				}
			}
			return true;
		}

		bool IsCatalogCollisionName(const FString& Name)
		{
			if (Name.IsEmpty() || Name.TrimStartAndEnd() != Name
				|| Name.Equals(TEXT("None"), ESearchCase::IgnoreCase))
			{
				return false;
			}
			for (TCHAR Character : Name)
			{
				if (Character < 0x20 || (Character >= 0x7f && Character <= 0x9f))
				{
					return false;
				}
			}
			return true;
		}

		/** Accept only the canonical decimal slots emitted by the Rust generator. */
		bool IsCatalogIndex(const FString& Text, int32& Out)
		{
			if (Text.IsEmpty() || Text.Len() > 2 || (Text.Len() == 2 && Text[0] == TEXT('0')))
			{
				return false;
			}
			Out = 0;
			for (TCHAR Digit : Text)
			{
				if (Digit < TEXT('0') || Digit > TEXT('9'))
				{
					return false;
				}
				Out = Out * 10 + (Digit - TEXT('0'));
			}
			return Out < 64;
		}

		bool ValidateCatalogRow(const FString& Row, FString& Kind, FString& Name,
			TSet<int32>& ChannelSlots, TSet<uint64>& QuerySlots)
		{
			TArray<FString> Fields;
			Row.ParseIntoArray(Fields, TEXT("\t"), false);
			if (Fields.Num() < 2)
			{
				return false;
			}
			Kind = Fields[0];
			Name = Fields[1];
			if (Kind == TEXT("tag"))
			{
				return Fields.Num() == 2 && IsCatalogTagName(Name);
			}
			if (Kind == TEXT("profile"))
			{
				return Fields.Num() == 2 && IsCatalogCollisionName(Name);
			}
			if (Kind != TEXT("channel") || Fields.Num() != 5 || !IsCatalogCollisionName(Name))
			{
				return false;
			}
			int32 Channel = 0;
			int32 Query = 0;
			const bool bObject = Fields[3] == TEXT("object");
			const bool bTrace = Fields[3] == TEXT("trace");
			if (!IsCatalogIndex(Fields[2], Channel) || !IsCatalogIndex(Fields[4], Query)
				|| bObject == bTrace)
			{
				return false;
			}
			const uint64 QueryKey = (static_cast<uint64>(bTrace ? 1 : 0) << 32) | static_cast<uint64>(Query);
			if (ChannelSlots.Contains(Channel) || QuerySlots.Contains(QueryKey))
			{
				return false;
			}
			ChannelSlots.Add(Channel);
			QuerySlots.Add(QueryKey);
			return true;
		}
	}

	FString GetSnapshotPath(const TCHAR* FileName)
	{
		return FPaths::ConvertRelativePathToFull(
			FPaths::Combine(FPaths::ProjectIntermediateDir(), TEXT("Rureal/Content"), FileName));
	}

	bool PublishCatalog(const FString& Output, const TCHAR* Header, TArray<FString>& Rows)
	{
		TMap<FString, FString> Symbols;
		Symbols.Reserve(Rows.Num());
		TSet<int32> ChannelSlots;
		TSet<uint64> QuerySlots;
		for (const FString& Row : Rows)
		{
			FString Kind, Name;
			if (!ValidateCatalogRow(Row, Kind, Name, ChannelSlots, QuerySlots))
			{
				UE_LOG(LogRurealContentSnapshot, Error, TEXT("Invalid catalog row: %s"), *Row);
				return false;
			}

			// Match xtask::content::symbol: one underscore per Unicode scalar, not UTF-16 unit.
			FString Symbol = Kind.ToUpper() + TEXT("_");
			const FTCHARToUTF8 Utf8(*Name);
			for (int32 Index = 0; Index < Utf8.Length(); ++Index)
			{
				const uint8 Byte = static_cast<uint8>(Utf8.Get()[Index]);
				if ((Byte & 0xc0) != 0x80)
				{
					Symbol.AppendChar(Byte < 128 && FChar::IsAlnum(Byte) ? FChar::ToUpper(Byte) : TEXT('_'));
				}
			}
			if (const FString* Other = Symbols.Find(Symbol))
			{
				UE_LOG(LogRurealContentSnapshot, Error, TEXT("Catalog conflict at Rust constant %s: '%s' and '%s'"),
					*Symbol, **Other, *Name);
				return false;
			}
			Symbols.Add(MoveTemp(Symbol), MoveTemp(Name));
		}
		return Publish(Output, Header, Rows);
	}

	bool Publish(const FString& Output, const TCHAR* Header, TArray<FString>& Rows)
	{
		Rows.Sort([](const FString& Left, const FString& Right) { return Left.Compare(Right, ESearchCase::CaseSensitive) < 0; });
		FString Snapshot = Header;
		Snapshot.AppendChar(TEXT('\n'));
		for (const FString& Row : Rows)
		{
			Snapshot += Row;
			Snapshot.AppendChar(TEXT('\n'));
		}

		const FTCHARToUTF8 Utf8(*Snapshot);
		TArray<uint8> Existing;
		if (FFileHelper::LoadFileToArray(Existing, *Output, FILEREAD_Silent)
			&& Existing.Num() == Utf8.Length()
			&& FMemory::Memcmp(Existing.GetData(), Utf8.Get(), Utf8.Length()) == 0)
		{
			UE_LOG(LogRurealContentSnapshot, Display, TEXT("Content snapshot unchanged: %s"), *Output);
			return true;
		}

		IFileManager& Files = IFileManager::Get();
		const FString Directory = FPaths::GetPath(Output);
		Files.MakeDirectory(*Directory, true);
		if (!Files.DirectoryExists(*Directory))
		{
			UE_LOG(LogRurealContentSnapshot, Error, TEXT("Could not create content snapshot directory: %s"), *Directory);
			return false;
		}
		const FString Temp = Output + TEXT(".") + FGuid::NewGuid().ToString(EGuidFormats::Digits) + TEXT(".tmp");
		if (!FFileHelper::SaveStringToFile(Snapshot, *Temp, FFileHelper::EEncodingOptions::ForceUTF8WithoutBOM))
		{
			Files.Delete(*Temp, false, true);
			UE_LOG(LogRurealContentSnapshot, Error, TEXT("Could not write content snapshot: %s"), *Temp);
			return false;
		}

		// Rename in the same directory without removing the old snapshot first.
		std::error_code Error;
		std::filesystem::rename(NativePath(Temp), NativePath(Output), Error);
		if (Error)
		{
			Files.Delete(*Temp, false, true);
			UE_LOG(LogRurealContentSnapshot, Error, TEXT("Could not replace content snapshot %s (error %d)"), *Output, Error.value());
			return false;
		}

		UE_LOG(LogRurealContentSnapshot, Display, TEXT("Content snapshot written: %s"), *Output);
		return true;
	}
}
