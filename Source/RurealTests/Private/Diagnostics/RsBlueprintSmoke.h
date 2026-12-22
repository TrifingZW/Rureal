#pragma once

/** 创建、编译并检验 Rust 测试 Actor 的蓝图子类。 */
void RurealRunBlueprintSubclassSmokeTest();

/** 编译 Rust 类的拥有蓝图，并验证生成的类完整保留。 */
void RurealRunOwnedBlueprintCompilerSmokeTest();

/** 验证应用于生成脚本类型及其成员的默认编辑器元数据。 */
void RurealRunMetadataSmokeTest();

/** 创建并保存一个蓝图子类资产，供持久化探测使用。 */
void RurealCreatePersistentBlueprint();

/** 加载已持久化的蓝图子类，并校验其脚本父类。 */
void RurealVerifyPersistentBlueprint();
