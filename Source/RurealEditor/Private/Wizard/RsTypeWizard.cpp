#include "Wizard/RsTypeWizard.h"

#include "Framework/Application/SlateApplication.h"
#include "HAL/FileManager.h"
#include "HotReload/RsHotReload.h"
#include "Misc/FileHelper.h"
#include "Misc/Paths.h"
#include "Navigation/RsSourceCodeNavigation.h"
#include "RurealEditor.h"
#include "Widgets/Input/SButton.h"
#include "Widgets/Input/SComboBox.h"
#include "Widgets/Input/SEditableTextBox.h"
#include "Widgets/Layout/SBorder.h"
#include "Widgets/SBoxPanel.h"
#include "Widgets/SWindow.h"
#include "Widgets/Text/STextBlock.h"

#define LOCTEXT_NAMESPACE "RsTypeWizard"

namespace
{
	TArray<TSharedPtr<FString>> MakeKinds()
	{
		return {
			MakeShared<FString>(TEXT("actor")),
			MakeShared<FString>(TEXT("component")),
			MakeShared<FString>(TEXT("object")),
			MakeShared<FString>(TEXT("struct")),
			MakeShared<FString>(TEXT("enum")),
			MakeShared<FString>(TEXT("interface")),
			MakeShared<FString>(TEXT("subsystem")),
			MakeShared<FString>(TEXT("player_controller")),
			MakeShared<FString>(TEXT("game_mode")),
			MakeShared<FString>(TEXT("widget")),
			MakeShared<FString>(TEXT("save_game")),
			MakeShared<FString>(TEXT("developer_settings")),
			MakeShared<FString>(TEXT("async_action")),
			MakeShared<FString>(TEXT("cheat_manager")),
			MakeShared<FString>(TEXT("primary_data_asset")),
			MakeShared<FString>(TEXT("replicated_object")),
			MakeShared<FString>(TEXT("editor_subsystem")),
		};
	}

	bool TryReadPackageName(const FString& ManifestPath, FString& OutName)
	{
		FString Contents;
		if (!FFileHelper::LoadFileToString(Contents, *ManifestPath))
		{
			return false;
		}

		TArray<FString> Lines;
		Contents.ParseIntoArrayLines(Lines);
		FString Section;
		bool bHasCdylib = false;
		bool bInCrateType = false;
		for (const FString& RawLine : Lines)
		{
			const FString Line = RawLine.TrimStartAndEnd();
			if (Line.StartsWith(TEXT("[")) && Line.EndsWith(TEXT("]")))
			{
				Section = Line;
				bInCrateType = false;
				continue;
			}
			if (Section == TEXT("[package]"))
			{
				int32 EqualsIndex = INDEX_NONE;
				if (Line.FindChar(TEXT('='), EqualsIndex)
					&& Line.Left(EqualsIndex).TrimStartAndEnd() == TEXT("name"))
				{
					const FString Value = Line.Mid(EqualsIndex + 1).TrimStartAndEnd();
					if (Value.StartsWith(TEXT("\"")))
					{
						const int32 EndQuote = Value.Find(
							TEXT("\""), ESearchCase::CaseSensitive, ESearchDir::FromStart, 1);
						if (EndQuote > 1)
						{
							OutName = Value.Mid(1, EndQuote - 1);
						}
					}
				}
				continue;
			}
			if (Section != TEXT("[lib]"))
			{
				continue;
			}
			if (Line.Contains(TEXT("crate-type")))
			{
				bInCrateType = !Line.Contains(TEXT("]"));
			}
			if ((bInCrateType || Line.Contains(TEXT("crate-type"))) && Line.Contains(TEXT("cdylib")))
			{
				bHasCdylib = true;
			}
			if (bInCrateType && Line.Contains(TEXT("]")))
			{
				bInCrateType = false;
			}
		}
		return !OutName.IsEmpty() && bHasCdylib;
	}

	FString DetectDefaultModule()
	{
		const FString RustDir = FPaths::Combine(FPaths::ProjectDir(), TEXT("Rust"));
		TArray<FString> DirectoryNames;
		IFileManager::Get().FindFiles(
			DirectoryNames, *FPaths::Combine(RustDir, TEXT("*")), false, true);
		DirectoryNames.Sort();
		for (const FString& Name : DirectoryNames)
		{
			if (Name.StartsWith(TEXT(".")) || Name == TEXT("target") || Name == TEXT("bin")
				|| Name == TEXT("obj") || Name == TEXT("crates"))
			{
				continue;
			}
			FString PackageName;
			if (TryReadPackageName(FPaths::Combine(RustDir, Name, TEXT("Cargo.toml")), PackageName))
			{
				return Name;
			}
		}

		// 旧项目：从根 workspace 成员中取第一个模块目录名。
		const FString Workspace = FPaths::Combine(RustDir, TEXT("Cargo.toml"));
		FString Contents;
		if (FFileHelper::LoadFileToString(Contents, *Workspace))
		{
			const int32 Members = Contents.Find(TEXT("members"));
			const int32 QuoteStart = Members == INDEX_NONE
				? INDEX_NONE
				: Contents.Find(TEXT("\""), ESearchCase::CaseSensitive, ESearchDir::FromStart, Members);
			const int32 QuoteEnd = QuoteStart == INDEX_NONE
				? INDEX_NONE
				: Contents.Find(TEXT("\""), ESearchCase::CaseSensitive, ESearchDir::FromStart, QuoteStart + 1);
			if (QuoteStart != INDEX_NONE && QuoteEnd > QuoteStart + 1)
			{
				FString Member = Contents.Mid(QuoteStart + 1, QuoteEnd - QuoteStart - 1);
				int32 Slash = INDEX_NONE;
				if (Member.FindLastChar(TEXT('/'), Slash) || Member.FindLastChar(TEXT('\\'), Slash))
				{
					Member = Member.Mid(Slash + 1);
				}
				if (!Member.IsEmpty())
				{
					return Member;
				}
			}
		}
		return TEXT("my-module");
	}

	bool IsValidWizardModuleName(const FString& Value)
	{
		if (Value.IsEmpty() || Value[0] < TEXT('a') || Value[0] > TEXT('z')
			|| Value.EndsWith(TEXT("-")))
		{
			return false;
		}
		for (const TCHAR Character : Value)
		{
			if (!((Character >= TEXT('a') && Character <= TEXT('z'))
				|| (Character >= TEXT('0') && Character <= TEXT('9'))
				|| Character == TEXT('-') || Character == TEXT('_')))
			{
				return false;
			}
		}
		return true;
	}

	bool IsValidIdentifier(const FString& Value)
	{
		if (Value.IsEmpty())
		{
			return false;
		}
		for (int32 Index = 0; Index < Value.Len(); ++Index)
		{
			const TCHAR Character = Value[Index];
			if (!(FChar::IsAlpha(Character) || FChar::IsDigit(Character) || Character == TEXT('_'))
				|| (Index == 0 && FChar::IsDigit(Character)))
			{
				return false;
			}
		}
		return true;
	}

	FString ToPascal(const FString& Value)
	{
		FString Result;
		bool bUppercase = true;
		for (const TCHAR Character : Value)
		{
			if (Character == TEXT('_'))
			{
				bUppercase = true;
				continue;
			}
			Result.AppendChar(bUppercase ? FChar::ToUpper(Character) : Character);
			bUppercase = false;
		}
		return Result;
	}

	FString ToSnake(const FString& Value)
	{
		FString Result;
		for (int32 Index = 0; Index < Value.Len(); ++Index)
		{
			const TCHAR Character = Value[Index];
			if (FChar::IsUpper(Character))
			{
				if (Index > 0)
				{
					Result.AppendChar(TEXT('_'));
				}
				Result.AppendChar(FChar::ToLower(Character));
			}
			else
			{
				Result.AppendChar(Character);
			}
		}
		return Result;
	}
}

void FRsTypeWizard::Open(const TFunction<void(const FString&)>& OnCreated)
{
	const TSharedPtr<TArray<TSharedPtr<FString>>> Kinds = MakeShared<TArray<TSharedPtr<FString>>>(MakeKinds());
	const TSharedPtr<FString> SelectedKind = MakeShared<FString>(TEXT("actor"));

	TSharedPtr<SEditableTextBox> ModuleBox;
	TSharedPtr<SEditableTextBox> NameBox;
	TSharedPtr<TSharedPtr<SWindow>> WindowRef = MakeShared<TSharedPtr<SWindow>>();

	TSharedPtr<SWindow> Window = SNew(SWindow)
		.Title(LOCTEXT("Title", "Create Rust Type"))
		.SizingRule(ESizingRule::Autosized)
		.SupportsMinimize(false)
		.SupportsMaximize(false)
		[
			SNew(SBorder)
			.Padding(12.0f)
			[
				SNew(SVerticalBox)
				+ SVerticalBox::Slot().AutoHeight().Padding(0.0f, 4.0f)
				[
					SNew(STextBlock).Text(LOCTEXT("ModuleLabel", "Module"))
				]
				+ SVerticalBox::Slot().AutoHeight().Padding(0.0f, 4.0f)
				[
					SAssignNew(ModuleBox, SEditableTextBox)
					.Text(FText::FromString(DetectDefaultModule()))
				]
				+ SVerticalBox::Slot().AutoHeight().Padding(0.0f, 4.0f)
				[
					SNew(STextBlock).Text(LOCTEXT("TypeLabel", "Type name"))
				]
				+ SVerticalBox::Slot().AutoHeight().Padding(0.0f, 4.0f)
				[
					SAssignNew(NameBox, SEditableTextBox)
					.Text(FText::FromString(TEXT("MyRustType")))
				]
				+ SVerticalBox::Slot().AutoHeight().Padding(0.0f, 4.0f)
				[
					SNew(STextBlock).Text(LOCTEXT("KindLabel", "Kind"))
				]
				+ SVerticalBox::Slot().AutoHeight().Padding(0.0f, 4.0f)
				[
					SNew(SComboBox<TSharedPtr<FString>>)
					.OptionsSource(Kinds.Get())
					.InitiallySelectedItem((*Kinds)[0])
					.OnGenerateWidget_Lambda([Kinds](TSharedPtr<FString> Item)
					{
						return SNew(STextBlock).Text(FText::FromString(Item.IsValid() ? *Item : FString()));
					})
					.OnSelectionChanged_Lambda([Kinds, SelectedKind](TSharedPtr<FString> Item, ESelectInfo::Type)
					{
						if (Item.IsValid())
						{
							*SelectedKind = *Item;
						}
					})
					[
						SNew(STextBlock).Text_Lambda([SelectedKind]()
						{
							return FText::FromString(*SelectedKind);
						})
					]
				]
				+ SVerticalBox::Slot().AutoHeight().Padding(0.0f, 8.0f)
				[
					SNew(SHorizontalBox)
					+ SHorizontalBox::Slot().AutoWidth().Padding(0.0f, 0.0f, 8.0f, 0.0f)
					[
						SNew(SButton)
						.Text(LOCTEXT("Create", "Create"))
						.OnClicked_Lambda([OnCreated, ModuleBox, NameBox, SelectedKind, WindowRef]()
						{
							const FString Module = ModuleBox->GetText().ToString().TrimStartAndEnd();
							const FString Name = NameBox->GetText().ToString().TrimStartAndEnd();
							const FString Kind = *SelectedKind;
							if (!IsValidWizardModuleName(Module) || !IsValidIdentifier(Name))
							{
								UE_LOG(LogRurealEditor, Error,
									TEXT("Rust type wizard: module must be a kebab-case ASCII identifier starting with a lowercase letter; type name must contain ASCII letters, digits or underscores."));
								return FReply::Handled();
							}

							const FString ModuleDir = FPaths::Combine(FPaths::ProjectDir(), TEXT("Rust"), Module);
							const FString CratesModuleDir = FPaths::Combine(
								FPaths::ProjectDir(), TEXT("Rust"), TEXT("crates"), Module);
							const FString ResolvedModuleDir = FPaths::DirectoryExists(ModuleDir)
								? ModuleDir
								: (FPaths::DirectoryExists(CratesModuleDir) ? CratesModuleDir : ModuleDir);
							const FString SourcePath = FPaths::Combine(
								ResolvedModuleDir,
								TEXT("src"),
								FString::Printf(TEXT("%s.rs"), *ToSnake(ToPascal(Name))));
							if (FPaths::FileExists(SourcePath))
							{
								UE_LOG(LogRurealEditor, Error,
									TEXT("Rust type wizard: refusing to overwrite existing file %s."),
									*SourcePath);
								return FReply::Handled();
							}

							FString Message;
							const FString Arguments = FString::Printf(
								TEXT("new --module \"%s\" --class \"%s\" --kind %s"),
								*Module,
								*Name,
								*Kind);
							if (!RurealRunCargo(Arguments, Message))
							{
								UE_LOG(LogRurealEditor, Error, TEXT("Rust type creation failed:\n%s"), *Message);
								return FReply::Handled();
							}

							if (OnCreated)
							{
								OnCreated(SourcePath);
							}

							FRsSourceCodeNavigation::OpenFile(SourcePath, 1);
							if (WindowRef->IsValid())
							{
								(*WindowRef)->RequestDestroyWindow();
							}
							return FReply::Handled();
						})
					]
					+ SHorizontalBox::Slot().AutoWidth()
					[
						SNew(SButton)
						.Text(LOCTEXT("Cancel", "Cancel"))
						.OnClicked_Lambda([WindowRef]()
						{
							if (WindowRef->IsValid())
							{
								(*WindowRef)->RequestDestroyWindow();
							}
							return FReply::Handled();
						})
					]
				]
			]
		];

	*WindowRef = Window;
	FSlateApplication::Get().AddModalWindow(Window.ToSharedRef(), nullptr);
}

#undef LOCTEXT_NAMESPACE
