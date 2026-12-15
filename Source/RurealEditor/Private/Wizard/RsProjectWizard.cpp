#include "Wizard/RsProjectWizard.h"

#include "Framework/Application/SlateApplication.h"
#include "HAL/PlatformProcess.h"
#include "HotReload/RsHotReload.h"
#include "Misc/Paths.h"
#include "RurealEditor.h"
#include "Widgets/Input/SButton.h"
#include "Widgets/Input/SEditableTextBox.h"
#include "Widgets/Layout/SBorder.h"
#include "Widgets/SBoxPanel.h"
#include "Widgets/SWindow.h"
#include "Widgets/Text/STextBlock.h"

#define LOCTEXT_NAMESPACE "RsProjectWizard"

namespace
{
	FString ProjectNameToPascal(const FString& Value)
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

	bool IsSafeProjectName(const FString& Name)
	{
		if (Name.IsEmpty() || !FChar::IsAlpha(Name[0]))
		{
			return false;
		}
		for (const TCHAR Character : Name)
		{
			if (!(FChar::IsAlpha(Character) || FChar::IsDigit(Character) || Character == TEXT('_')))
			{
				return false;
			}
		}
		return true;
	}

	bool HasUnsafeShellCharacter(const FString& Value)
	{
		for (const TCHAR Character : Value)
		{
			if (Character == TEXT('"') || Character == TEXT('%') || Character == TEXT('\r')
				|| Character == TEXT('\n') || Character == TEXT('\0'))
			{
				return true;
			}
		}
		return false;
	}
}

void FRsProjectWizard::Open()
{
	TSharedPtr<SEditableTextBox> NameBox;
	TSharedPtr<SEditableTextBox> DestinationBox;
	TSharedPtr<TSharedPtr<SWindow>> WindowRef = MakeShared<TSharedPtr<SWindow>>();

	const FString DefaultDestination = FPaths::ConvertRelativePathToFull(
		FPaths::Combine(FPaths::ProjectDir(), TEXT("..")));

	TSharedPtr<SWindow> Window = SNew(SWindow)
		.Title(LOCTEXT("Title", "Create Rust Game Project"))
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
					SNew(STextBlock).Text(LOCTEXT("NameLabel", "Project name"))
				]
				+ SVerticalBox::Slot().AutoHeight().Padding(0.0f, 4.0f)
				[
					SAssignNew(NameBox, SEditableTextBox)
					.Text(FText::FromString(TEXT("MyRustGame")))
				]
				+ SVerticalBox::Slot().AutoHeight().Padding(0.0f, 4.0f)
				[
					SNew(STextBlock).Text(LOCTEXT("DestinationLabel", "Destination directory"))
				]
				+ SVerticalBox::Slot().AutoHeight().Padding(0.0f, 4.0f)
				[
					SAssignNew(DestinationBox, SEditableTextBox)
					.Text(FText::FromString(DefaultDestination))
				]
				+ SVerticalBox::Slot().AutoHeight().Padding(0.0f, 8.0f)
				[
					SNew(SHorizontalBox)
					+ SHorizontalBox::Slot().AutoWidth().Padding(0.0f, 0.0f, 8.0f, 0.0f)
					[
						SNew(SButton)
						.Text(LOCTEXT("Create", "Create"))
						.OnClicked_Lambda([NameBox, DestinationBox, WindowRef]()
						{
							const FString Name = NameBox->GetText().ToString().TrimStartAndEnd();
							const FString DestinationInput = DestinationBox->GetText().ToString().TrimStartAndEnd();
							if (Name.IsEmpty() || DestinationInput.IsEmpty())
							{
								UE_LOG(LogRurealEditor, Error, TEXT("Rust project wizard: name and destination are required."));
								return FReply::Handled();
							}

							if (Name.Len() > 64 || !IsSafeProjectName(Name))
							{
								UE_LOG(LogRurealEditor, Error, TEXT("Rust project wizard: name must be ASCII letters, digits or underscores and start with a letter."));
								return FReply::Handled();
							}

							const FString Destination = FPaths::ConvertRelativePathToFull(DestinationInput);
							if (HasUnsafeShellCharacter(Destination))
							{
								UE_LOG(LogRurealEditor, Error, TEXT("Rust project wizard: destination contains unsupported characters."));
								return FReply::Handled();
							}

							const FString ProjectRoot = FPaths::Combine(Destination, ProjectNameToPascal(Name));
							if (!FPaths::DirectoryExists(Destination))
							{
								UE_LOG(LogRurealEditor, Error, TEXT("Rust project wizard: destination directory does not exist: %s"), *Destination);
								return FReply::Handled();
							}
							if (FPaths::DirectoryExists(ProjectRoot))
							{
								UE_LOG(LogRurealEditor, Error, TEXT("Rust project wizard: target already exists: %s"), *ProjectRoot);
								return FReply::Handled();
							}

							FString Message;
							const FString Arguments = FString::Printf(
								TEXT("new --game \"%s\" --destination \"%s\""),
								*Name,
								*Destination);
							if (!RurealRunCargo(Arguments, Message))
							{
								UE_LOG(LogRurealEditor, Error, TEXT("Rust project creation failed:\n%s"), *Message);
								return FReply::Handled();
							}

							FPlatformProcess::ExploreFolder(*ProjectRoot);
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
