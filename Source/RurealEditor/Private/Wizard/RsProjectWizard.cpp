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
							const FString Destination = DestinationBox->GetText().ToString().TrimStartAndEnd();
							if (Name.IsEmpty() || Destination.IsEmpty())
							{
								UE_LOG(LogRurealEditor, Error, TEXT("Rust project wizard: name and destination are required."));
								return FReply::Handled();
							}

							if (Name.Len() > 64 || !FChar::IsAlpha(Name[0]))
							{
								UE_LOG(LogRurealEditor, Error, TEXT("Rust project wizard: name must start with a letter and be at most 64 characters."));
								return FReply::Handled();
							}

							const FString ProjectRoot = FPaths::Combine(Destination, Name);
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
