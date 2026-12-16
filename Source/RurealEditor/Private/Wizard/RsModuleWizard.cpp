#include "Wizard/RsModuleWizard.h"

#include "Framework/Application/SlateApplication.h"
#include "HotReload/RsHotReload.h"
#include "Misc/Paths.h"
#include "Navigation/RsSourceCodeNavigation.h"
#include "RurealEditor.h"
#include "Widgets/Input/SButton.h"
#include "Widgets/Input/SEditableTextBox.h"
#include "Widgets/Layout/SBorder.h"
#include "Widgets/SBoxPanel.h"
#include "Widgets/SWindow.h"
#include "Widgets/Text/STextBlock.h"

#define LOCTEXT_NAMESPACE "RsModuleWizard"

namespace
{
	bool IsAsciiLower(const TCHAR Character)
	{
		return Character >= TEXT('a') && Character <= TEXT('z');
	}

	bool IsAsciiDigit(const TCHAR Character)
	{
		return Character >= TEXT('0') && Character <= TEXT('9');
	}

	bool IsValidModuleName(const FString& Value)
	{
		if (Value.IsEmpty() || !IsAsciiLower(Value[0]) || Value.EndsWith(TEXT("-")))
		{
			return false;
		}
		for (const TCHAR Character : Value)
		{
			if (!IsAsciiLower(Character) && !IsAsciiDigit(Character)
				&& Character != TEXT('-') && Character != TEXT('_'))
			{
				return false;
			}
		}
		return true;
	}

	FString ModuleCrateDir(const FString& Module)
	{
		const FString RustDir = FPaths::Combine(FPaths::ProjectDir(), TEXT("Rust"));
		const FString CratesDir = FPaths::Combine(RustDir, TEXT("crates"), Module);
		return FPaths::DirectoryExists(CratesDir) ? CratesDir : FPaths::Combine(RustDir, Module);
	}

	bool ModuleDirExists(const FString& Module)
	{
		const FString RustDir = FPaths::Combine(FPaths::ProjectDir(), TEXT("Rust"));
		return FPaths::DirectoryExists(FPaths::Combine(RustDir, TEXT("crates"), Module))
			|| FPaths::DirectoryExists(FPaths::Combine(RustDir, Module));
	}

	FString TruncateMessage(const FString& Message)
	{
		return Message.Len() > 1000 ? Message.Left(1000) : Message;
	}
}

void FRsModuleWizard::Open(const TFunction<void(const FString&)>& OnCreated)
{
	TSharedPtr<SEditableTextBox> NameBox;
	TSharedPtr<STextBlock> ErrorText;
	TSharedPtr<TSharedPtr<SWindow>> WindowRef = MakeShared<TSharedPtr<SWindow>>();

	TSharedPtr<SWindow> Window = SNew(SWindow)
		.Title(LOCTEXT("Title", "Create Rust Module"))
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
					SNew(STextBlock).Text(LOCTEXT("ModuleLabel", "Module name"))
				]
				+ SVerticalBox::Slot().AutoHeight().Padding(0.0f, 4.0f)
				[
					SAssignNew(NameBox, SEditableTextBox)
					.Text(FText::FromString(TEXT("my-module")))
				]
				+ SVerticalBox::Slot().AutoHeight().Padding(0.0f, 4.0f)
				[
					SNew(STextBlock)
					.AutoWrapText(true)
					.WrapTextAt(420.0f)
					.Text(LOCTEXT("Hint", "Creates a new independent script crate under Rust/<module>."))
				]
				+ SVerticalBox::Slot().AutoHeight().Padding(0.0f, 4.0f)
				[
					SAssignNew(ErrorText, STextBlock)
					.AutoWrapText(true)
					.WrapTextAt(420.0f)
					.ColorAndOpacity(FSlateColor(FLinearColor(1.0f, 0.35f, 0.35f)))
				]
				+ SVerticalBox::Slot().AutoHeight().Padding(0.0f, 8.0f)
				[
					SNew(SHorizontalBox)
					+ SHorizontalBox::Slot().AutoWidth().Padding(0.0f, 0.0f, 8.0f, 0.0f)
					[
						SNew(SButton)
						.Text(LOCTEXT("Create", "Create"))
						.OnClicked_Lambda([OnCreated, NameBox, ErrorText, WindowRef]()
						{
							const FString Module = NameBox->GetText().ToString().TrimStartAndEnd();
							if (!IsValidModuleName(Module))
							{
								ErrorText->SetText(LOCTEXT("InvalidName", "Module name must be a kebab-case ASCII identifier starting with a lowercase letter (for example my-module)."));
								return FReply::Handled();
							}
							if (ModuleDirExists(Module))
							{
								ErrorText->SetText(FText::Format(
									LOCTEXT("ModuleExists", "Module already exists: {0}"),
									FText::FromString(Module)));
								return FReply::Handled();
							}

							FString Message;
							const FString Arguments = FString::Printf(TEXT("new --module \"%s\""), *Module);
							if (!RurealRunCargo(Arguments, Message))
							{
								UE_LOG(LogRurealEditor, Error, TEXT("Rust module creation failed:\n%s"), *Message);
								ErrorText->SetText(Message.IsEmpty()
									? LOCTEXT("CreateFailed", "cargo xtask new --module failed.")
									: FText::FromString(TruncateMessage(Message)));
								return FReply::Handled();
							}

							const FString SourcePath = FPaths::Combine(
								ModuleCrateDir(Module), TEXT("src"), TEXT("lib.rs"));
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
