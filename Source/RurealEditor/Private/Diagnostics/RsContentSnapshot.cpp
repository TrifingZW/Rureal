#include "RsContentSnapshot.h"

#include "Containers/Map.h"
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
		for (const FString& Row : Rows)
		{
			FString Kind, Name;
			if (!Row.Split(TEXT("\t"), &Kind, &Name)
				|| (Kind != TEXT("tag") && Kind != TEXT("channel") && Kind != TEXT("profile")))
			{
				UE_LOG(LogRurealContentSnapshot, Error, TEXT("Invalid catalog row: %s"), *Row);
				return false;
			}
			int32 End = INDEX_NONE;
			if (Name.FindChar(TEXT('\t'), End))
			{
				Name.LeftInline(End);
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
