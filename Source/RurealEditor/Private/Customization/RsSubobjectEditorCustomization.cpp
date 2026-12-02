#include "Customization/RsSubobjectEditorCustomization.h"

#include "Engine/Blueprint.h"
#include "Navigation/RsSourceCodeNavigation.h"
#include "SourceCodeNavigation.h"
#include "Styling/AppStyle.h"
#include "SubobjectData.h"
#include "Types/RsBlueprint.h"
#include "Types/RsClass.h"
#include "Widgets/Input/SHyperlink.h"

#define LOCTEXT_NAMESPACE "RsSubobjectEditorCustomization"

#if UE_VERSION_OLDER_THAN(5, 8, 0)
TSharedPtr<SWidget> FRsSubobjectEditorCustomization::GetControlsWidget(const FSubobjectData& Data) const
#else
TSharedPtr<SWidget> FRsSubobjectEditorCustomization::GetControlsWidget(
	TSharedRef<SSubobjectEditor>& SubobjectEditor,
	const FSubobjectData& Data) const
#endif
{
	const UClass* SourceClass = nullptr;

	if (!Data.IsNativeComponent())
	{
		if (const URsBlueprint* Blueprint = Cast<URsBlueprint>(Data.GetBlueprint()))
		{
			SourceClass = Blueprint->GeneratedClass;
		}
	}

	if (SourceClass == nullptr)
	{
		if (const UObject* Object = Data.GetObject())
		{
			SourceClass = FRsSourceCodeNavigation::ResolveScriptClass(Object->GetClass());
		}
	}

	if (SourceClass == nullptr)
	{
		if (const UBlueprint* Blueprint = Data.GetBlueprint())
		{
			SourceClass = FRsSourceCodeNavigation::ResolveScriptClass(Blueprint->ParentClass);
		}
	}

	if (SourceClass == nullptr || Cast<URsClass>(SourceClass) == nullptr)
	{
		// 普通蓝图与原生组件继续使用引擎默认控件。
		return nullptr;
	}

	const TWeakObjectPtr<const UClass> WeakClass(SourceClass);
	return SNew(SHyperlink)
		.Style(FAppStyle::Get(), "Common.GotoNativeCodeHyperlink")
		.Text(LOCTEXT("EditInRust", "Edit in Rust"))
		.ToolTipText(FText::Format(
			LOCTEXT("OpenRustSourceTooltip", "Open the Rust declaration in {0}"),
			FSourceCodeNavigation::GetSelectedSourceCodeIDE()))
		.IsEnabled_Lambda([WeakClass]() { return WeakClass.IsValid(); })
		.OnNavigate_Lambda([WeakClass]()
		{
			FRsSourceCodeNavigation::OpenClass(WeakClass.Get());
		});
}

#undef LOCTEXT_NAMESPACE
