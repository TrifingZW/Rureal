#pragma once

class FRurealRuntimeHost;
class UClass;

namespace Rureal::Settings
{
	/** 接收后续发布，同时补登记编辑器加载前已经发布的设置类。 */
	void Startup(FRurealRuntimeHost& Host);
	void Shutdown();

	/** 仅管理本模块实际注册的区段；不会替换或撤销其它模块的同名设置页。 */
	void RegisterClass(UClass* Class);
	void UnregisterClass(UClass* Class);
}
