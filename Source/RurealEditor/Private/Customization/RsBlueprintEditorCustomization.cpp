#include "Customization/RsBlueprintEditorCustomization.h"

#include "BlueprintEditor.h"
#include "BlueprintEditorContext.h"
#include "BlueprintEditorModule.h"
#include "Customization/RsParentClassControls.h"
#include "Engine/Blueprint.h"
#include "Navigation/RsSourceCodeNavigation.h"
#include "ToolMenus.h"
#include "Types/RsClass.h"

FRsBlueprintEditorCustomization::FRsBlueprintEditorCustomization()
{
	if (UToolMenus* Menus = UToolMenus::TryGet())
	{
		MenuGeneratingHandle = Menus->OnPreGenerateWidget.AddRaw(
			this,
			&FRsBlueprintEditorCustomization::OnMenuGenerating);
	}

	if (FBlueprintEditorModule* Module = FModuleManager::GetModulePtr<FBlueprintEditorModule>(TEXT("Kismet")))
	{
		for (const TSharedRef<IBlueprintEditor>& Editor : Module->GetBlueprintEditors())
		{
			TrackEditor(StaticCastSharedRef<FBlueprintEditor>(Editor));
		}
	}
}

FRsBlueprintEditorCustomization::~FRsBlueprintEditorCustomization()
{
	if (UToolMenus* Menus = UToolMenus::TryGet())
	{
		Menus->OnPreGenerateWidget.Remove(MenuGeneratingHandle);
	}
	FTSTicker::GetCoreTicker().RemoveTicker(UpdateHandle);

	for (FEditorState& State : Editors)
	{
		Unbind(State);
		if (State.bOwnsOverlay)
		{
			if (TSharedPtr<FBlueprintEditor> Editor = State.Editor.Pin())
			{
				Editor->RegenerateMenusAndToolbars();
			}
		}
	}
}

void FRsBlueprintEditorCustomization::Unbind(FEditorState& State)
{
	if (UBlueprint* Blueprint = State.Blueprint.Get())
	{
		Blueprint->OnChanged().Remove(State.ChangedHandle);
		Blueprint->OnCompiled().Remove(State.CompiledHandle);
	}
}

void FRsBlueprintEditorCustomization::OnMenuGenerating(FName Name, const FToolMenuContext& Context)
{
	const UBlueprintEditorToolMenuContext* BlueprintContext = Context.FindContext<UBlueprintEditorToolMenuContext>();
	if (BlueprintContext == nullptr)
	{
		return;
	}

	if (TSharedPtr<FBlueprintEditor> Editor = BlueprintContext->BlueprintEditor.Pin())
	{
		if (Name == Editor->GetToolMenuName())
		{
			TrackEditor(Editor.ToSharedRef());
		}
	}
}

void FRsBlueprintEditorCustomization::TrackEditor(const TSharedRef<FBlueprintEditor>& Editor)
{
	for (int32 Index = Editors.Num() - 1; Index >= 0; --Index)
	{
		if (!Editors[Index].Editor.IsValid())
		{
			Unbind(Editors[Index]);
			Editors.RemoveAtSwap(Index);
		}
	}

	FEditorState* State = Editors.FindByPredicate(
		[&Editor](const FEditorState& Item) { return Item.Editor.Pin() == Editor; });
	if (State == nullptr)
	{
		UBlueprint* Blueprint = Editor->GetBlueprintObj();
		if (Blueprint == nullptr)
		{
			return;
		}

		State = &Editors.AddDefaulted_GetRef();
		State->Editor = Editor;
		State->Blueprint = Blueprint;
		State->ChangedHandle = Blueprint->OnChanged().AddRaw(
			this,
			&FRsBlueprintEditorCustomization::OnBlueprintChanged);
		State->CompiledHandle = Blueprint->OnCompiled().AddRaw(
			this,
			&FRsBlueprintEditorCustomization::OnBlueprintChanged);
	}

	QueueUpdate(*State);
}

void FRsBlueprintEditorCustomization::OnBlueprintChanged(UBlueprint* Blueprint)
{
	for (FEditorState& State : Editors)
	{
		if (State.Blueprint == Blueprint && State.Parent.Get() != Blueprint->ParentClass)
		{
			QueueUpdate(State);
		}
	}
}

void FRsBlueprintEditorCustomization::QueueUpdate(FEditorState& State)
{
	State.bPending = true;
	if (!UpdateHandle.IsValid())
	{
		// Kismet 在菜单生成后安装自己的 overlay；下一 tick 再替换。
		UpdateHandle = FTSTicker::GetCoreTicker().AddTicker(
			FTickerDelegate::CreateRaw(
				this,
				&FRsBlueprintEditorCustomization::UpdateOverlays));
	}
}

bool FRsBlueprintEditorCustomization::UpdateOverlays(float DeltaTime)
{
	(void)DeltaTime;
	UpdateHandle.Reset();

	TArray<TWeakPtr<FBlueprintEditor>> RestoreEditors;
	for (FEditorState& State : Editors)
	{
		if (!State.bPending)
		{
			continue;
		}
		State.bPending = false;

		TSharedPtr<FBlueprintEditor> Editor = State.Editor.Pin();
		UBlueprint* Blueprint = State.Blueprint.Get();
		if (!Editor.IsValid() || Blueprint == nullptr)
		{
			continue;
		}

		State.Parent = Blueprint->ParentClass;
		if (FRsSourceCodeNavigation::ResolveScriptClass(Blueprint->ParentClass) != nullptr)
		{
			State.bOwnsOverlay = true;
			Editor->SetMenuOverlay(MakeRsParentClassControls(Blueprint));
		}
		else if (State.bOwnsOverlay)
		{
			State.bOwnsOverlay = false;
			RestoreEditors.Add(Editor);
		}
	}

	// 菜单生成会重入 TrackEditor，可能移除过期记录。
	for (const TWeakPtr<FBlueprintEditor>& WeakEditor : RestoreEditors)
	{
		if (TSharedPtr<FBlueprintEditor> Editor = WeakEditor.Pin())
		{
			Editor->RegenerateMenusAndToolbars();
		}
	}
	return false;
}
