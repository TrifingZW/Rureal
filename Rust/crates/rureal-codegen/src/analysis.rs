//! 反射语料分析：加载分片、建立全局索引并产出确定性生成输入。
//!
//! 分析阶段不渲染源码，也不改变现有安全校验与跳过规则；它把读取、转换、
//! 排序和指纹组合集中到可独立验证的入口。

use crate::adapter::adapt_snapshot;
use crate::corpus::ValidatedCorpus;
use crate::fingerprint::artifact_abi_fingerprint;
use crate::model::{ClassDef, EnumDef, ShardAbiFingerprint, StructDef};
use crate::registry::{TypeKind, TypeRegistry};
use crate::render_cpp::{GlueShard, extract_shard};
use crate::snapshot::{load_snapshot, log_snapshot_diagnostics, validate_snapshot_fingerprint};
use rureal_ir::ModuleDeclaration;

/// 通过版本、摘要与身份校验后的完整生成输入。
#[derive(Clone)]
pub(crate) struct Analysis {
    pub(crate) inputs: Vec<String>,
    pub(crate) classes: Vec<ClassDef>,
    pub(crate) structs: Vec<StructDef>,
    pub(crate) enums: Vec<EnumDef>,
    pub(crate) registry: TypeRegistry,
    pub(crate) shard_fingerprints: Vec<ShardAbiFingerprint>,
    pub(crate) glue_shards: Vec<GlueShard>,
    pub(crate) abi_fingerprint: String,
    pub(crate) target_type: String,
    pub(crate) modules: Vec<ModuleDeclaration>,
}

/// 分析已通过清单验证的语料；输出顺序确定且与版本校验一致。
pub(crate) fn analyze_corpus(corpus: &ValidatedCorpus) -> Result<Analysis, String> {
    let target_type = corpus.manifest.identity.target_type.clone();
    let mut classes: Vec<ClassDef> = Vec::new();
    let mut structs: Vec<StructDef> = Vec::new();
    let mut enums: Vec<EnumDef> = Vec::new();
    let mut registry = TypeRegistry::new();
    let mut shard_fingerprints = Vec::new();
    let mut glue_shards: Vec<GlueShard> = Vec::new();
    let mut inputs = Vec::with_capacity(corpus.shards.len());

    for shard in &corpus.shards {
        let text = std::str::from_utf8(&shard.bytes).map_err(|error| {
            format!("{}: reflection JSON is not UTF-8: {error}", shard.path.display())
        })?;
        let source = shard.path.display().to_string();
        inputs.push(source.clone());
        let snapshot = load_snapshot(&source, text)?;
        log_snapshot_diagnostics(&source, &snapshot);
        let fingerprint = validate_snapshot_fingerprint(&source, &snapshot)?;
        glue_shards.push(extract_shard(&source, &fingerprint, &snapshot)?);
        shard_fingerprints.push(ShardAbiFingerprint {
            source: source.clone(),
            fingerprint,
        });

        let adapted = adapt_snapshot(&source, &snapshot)?;
        for class in adapted.classes {
            registry.register(&class.path, TypeKind::Class, &class.module, &source)?;
            classes.push(class);
        }
        for structure in adapted.structs {
            registry.register(&structure.path, TypeKind::Struct, &structure.module, &source)?;
            structs.push(structure);
        }
        for enumeration in adapted.enums {
            registry.register(&enumeration.path, TypeKind::Enum, &enumeration.module, &source)?;
            enums.push(enumeration);
        }
    }

    classes
        .sort_by(|left, right| left.name.cmp(&right.name).then_with(|| left.path.cmp(&right.path)));
    structs
        .sort_by(|left, right| left.name.cmp(&right.name).then_with(|| left.path.cmp(&right.path)));
    enums
        .sort_by(|left, right| left.name.cmp(&right.name).then_with(|| left.path.cmp(&right.path)));

    let abi_fingerprint = artifact_abi_fingerprint(
        &shard_fingerprints.iter().map(|entry| entry.fingerprint.clone()).collect::<Vec<_>>(),
    );
    let mut modules = corpus.module_manifest.modules.clone();
    modules.sort_by(|left, right| left.name.cmp(&right.name));

    Ok(Analysis {
        inputs,
        classes,
        structs,
        enums,
        registry,
        shard_fingerprints,
        glue_shards,
        abi_fingerprint,
        target_type,
        modules,
    })
}

pub(crate) fn log_unsupported(message: &str) {
    eprintln!("cargo:warning=rureal-codegen: skipped {message}");
}
