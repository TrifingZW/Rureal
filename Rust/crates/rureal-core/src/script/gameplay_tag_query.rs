//! 脚本侧的 GameplayTag 查询表达式。
//!
//! 表达式树在匹配层面镜像 Unreal `FGameplayTagQuery` 的语义；该类型不参与属性
//! 同步，也不解析引擎保存的二进制 token 流，仅作为 Rust 侧的查询值使用。

use crate::script::gameplay_tag::GameplayTag;
use crate::script::gameplay_tag_container::GameplayTagContainer;

/// 查询表达式节点。
#[derive(Clone, Default, PartialEq, Eq, Debug)]
enum QueryExpr {
    /// 未设置查询。
    #[default]
    Empty,
    /// 匹配单个标签。
    Tag {
        tag: GameplayTag,
        exact: bool,
    },
    /// 匹配一组标签。
    AllTags {
        container: GameplayTagContainer,
        exact: bool,
    },
    /// 全部子查询匹配。
    All(Vec<GameplayTagQuery>),
    /// 任一子查询匹配。
    Any(Vec<GameplayTagQuery>),
    /// 没有子查询匹配。
    None(Vec<GameplayTagQuery>),
}

/// 脚本侧的 GameplayTag 查询。
#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct GameplayTagQuery {
    expr: QueryExpr,
}

impl GameplayTagQuery {
    /// 创建未设置的查询。
    pub fn empty() -> Self {
        Self::default()
    }

    /// 查询是否未设置。
    pub fn is_empty(&self) -> bool {
        matches!(self.expr, QueryExpr::Empty)
    }

    /// 匹配标签或其任一子级标签。
    pub fn match_tag(tag: impl Into<GameplayTag>) -> Self {
        Self {
            expr: QueryExpr::Tag {
                tag: tag.into(),
                exact: false,
            },
        }
    }

    /// 精确匹配标签。
    pub fn match_tag_exact(tag: impl Into<GameplayTag>) -> Self {
        Self {
            expr: QueryExpr::Tag {
                tag: tag.into(),
                exact: true,
            },
        }
    }

    /// 匹配全部标签（含父级匹配）。
    pub fn match_all_tags(tags: impl IntoIterator<Item = GameplayTag>) -> Self {
        Self::from(GameplayTagContainer::from_tags(tags))
    }

    /// 精确匹配全部标签。
    pub fn match_all_tags_exact(tags: impl IntoIterator<Item = GameplayTag>) -> Self {
        Self {
            expr: QueryExpr::AllTags {
                container: GameplayTagContainer::from_tags(tags),
                exact: true,
            },
        }
    }

    /// 匹配任一标签（含父级匹配）。
    pub fn match_any_tags(tags: impl IntoIterator<Item = GameplayTag>) -> Self {
        Self::any(tags.into_iter().map(Self::match_tag))
    }

    /// 精确匹配任一标签。
    pub fn match_any_tags_exact(tags: impl IntoIterator<Item = GameplayTag>) -> Self {
        Self::any(tags.into_iter().map(Self::match_tag_exact))
    }

    /// 不匹配任何给定标签（含父级匹配）。
    pub fn match_no_tags(tags: impl IntoIterator<Item = GameplayTag>) -> Self {
        Self::none(tags.into_iter().map(Self::match_tag))
    }

    /// 全部子查询匹配；空子查询不匹配。
    pub fn all(queries: impl IntoIterator<Item = GameplayTagQuery>) -> Self {
        Self {
            expr: QueryExpr::All(queries.into_iter().collect()),
        }
    }

    /// 任一子查询匹配；空子查询不匹配。
    pub fn any(queries: impl IntoIterator<Item = GameplayTagQuery>) -> Self {
        Self {
            expr: QueryExpr::Any(queries.into_iter().collect()),
        }
    }

    /// 没有子查询匹配；空子查询视为匹配。
    pub fn none(queries: impl IntoIterator<Item = GameplayTagQuery>) -> Self {
        Self {
            expr: QueryExpr::None(queries.into_iter().collect()),
        }
    }

    /// 在标签容器上求值。
    pub fn matches(&self, container: &GameplayTagContainer) -> bool {
        self.expr.matches(container)
    }

    /// 稳定的可读表达式文本。
    pub fn describe(&self) -> String {
        let mut output = String::new();
        self.expr.write_describe(&mut output);
        output
    }
}

impl QueryExpr {
    fn matches(&self, tags: &GameplayTagContainer) -> bool {
        match self {
            Self::Empty => false,
            Self::Tag {
                tag,
                exact,
            } => {
                if *exact {
                    tags.has_tag_exact(tag)
                } else {
                    tags.has_tag(tag)
                }
            }
            Self::AllTags {
                container,
                exact,
            } => {
                !container.is_empty()
                    && if *exact {
                        tags.has_all_exact(container)
                    } else {
                        tags.has_all(container)
                    }
            }
            Self::All(queries) => {
                !queries.is_empty() && queries.iter().all(|query| query.matches(tags))
            }
            Self::Any(queries) => queries.iter().any(|query| query.matches(tags)),
            Self::None(queries) => !queries.iter().any(|query| query.matches(tags)),
        }
    }

    fn write_describe(&self, output: &mut String) {
        match self {
            Self::Empty => output.push_str("Empty()"),
            Self::Tag {
                tag,
                exact,
            } => {
                output.push_str(if *exact {
                    "TagExact("
                } else {
                    "Tag("
                });
                output.push_str(tag.as_str());
                output.push(')');
            }
            Self::AllTags {
                container,
                exact,
            } => {
                output.push_str(if *exact {
                    "AllTagsExact("
                } else {
                    "AllTags("
                });
                for (index, tag) in container.iter().enumerate() {
                    if index > 0 {
                        output.push_str(", ");
                    }
                    output.push_str(tag.as_str());
                }
                output.push(')');
            }
            Self::All(queries) => Self::write_group("All", queries, output),
            Self::Any(queries) => Self::write_group("Any", queries, output),
            Self::None(queries) => Self::write_group("None", queries, output),
        }
    }

    fn write_group(name: &str, queries: &[GameplayTagQuery], output: &mut String) {
        output.push_str(name);
        output.push('(');
        for (index, query) in queries.iter().enumerate() {
            if index > 0 {
                output.push_str(", ");
            }
            query.expr.write_describe(output);
        }
        output.push(')');
    }
}

impl From<GameplayTag> for GameplayTagQuery {
    fn from(tag: GameplayTag) -> Self {
        Self::match_tag(tag)
    }
}

impl From<GameplayTagContainer> for GameplayTagQuery {
    fn from(container: GameplayTagContainer) -> Self {
        Self {
            expr: QueryExpr::AllTags {
                container,
                exact: false,
            },
        }
    }
}

impl core::fmt::Display for GameplayTagQuery {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter.write_str(&self.describe())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn container(tags: &[&str]) -> GameplayTagContainer {
        GameplayTagContainer::from_tags(tags.iter().map(|tag| GameplayTag::new(*tag)))
    }

    #[test]
    fn hierarchical_and_exact_tag_matching() {
        let tags = container(&["A.B.C"]);

        assert!(GameplayTagQuery::match_tag("A.B").matches(&tags));
        assert!(!GameplayTagQuery::match_tag_exact("A.B").matches(&tags));
        assert!(GameplayTagQuery::match_tag_exact("A.B.C").matches(&tags));
        assert!(!GameplayTagQuery::match_tag("A.B.C.D").matches(&tags));
    }

    #[test]
    fn tag_set_matching_honors_exactness() {
        let tags = container(&["A.B.C", "D"]);

        assert!(
            GameplayTagQuery::match_all_tags([GameplayTag::new("A"), GameplayTag::new("D")])
                .matches(&tags)
        );
        assert!(
            !GameplayTagQuery::match_all_tags_exact(
                [GameplayTag::new("A"), GameplayTag::new("D"),]
            )
            .matches(&tags)
        );
        assert!(
            GameplayTagQuery::match_any_tags([GameplayTag::new("X"), GameplayTag::new("A.B")])
                .matches(&tags)
        );
        assert!(!GameplayTagQuery::match_any_tags_exact([GameplayTag::new("A.B")]).matches(&tags));
        assert!(!GameplayTagQuery::match_no_tags([GameplayTag::new("A")]).matches(&tags));
        assert!(GameplayTagQuery::match_no_tags([GameplayTag::new("X")]).matches(&tags));
    }

    #[test]
    fn combinators_follow_boolean_semantics() {
        let tags = container(&["A.B", "C"]);
        let has_a = GameplayTagQuery::match_tag("A.B");
        let has_x = GameplayTagQuery::match_tag("X");

        assert!(
            GameplayTagQuery::all([has_a.clone(), GameplayTagQuery::match_tag("C")]).matches(&tags)
        );
        assert!(!GameplayTagQuery::all([has_a.clone(), has_x.clone()]).matches(&tags));
        assert!(GameplayTagQuery::any([has_x.clone(), has_a.clone()]).matches(&tags));
        assert!(!GameplayTagQuery::any([has_x.clone()]).matches(&tags));
        assert!(GameplayTagQuery::none([has_x.clone()]).matches(&tags));
        assert!(!GameplayTagQuery::none([has_a, has_x]).matches(&tags));
    }

    #[test]
    fn empty_queries_never_match() {
        let tags = container(&["A"]);

        assert!(!GameplayTagQuery::default().matches(&tags));
        assert!(!GameplayTagQuery::empty().matches(&tags));
        assert!(GameplayTagQuery::empty().is_empty());
        assert!(!GameplayTagQuery::match_tag("A").is_empty());

        assert!(!GameplayTagQuery::match_all_tags([]).matches(&tags));
        assert!(!GameplayTagQuery::match_any_tags([]).matches(&tags));
        assert!(GameplayTagQuery::match_no_tags([]).matches(&tags));

        assert!(!GameplayTagQuery::all([]).matches(&tags));
        assert!(!GameplayTagQuery::any([]).matches(&tags));
        assert!(GameplayTagQuery::none([]).matches(&tags));
    }

    #[test]
    fn conversions_and_describe_are_stable() {
        let tags = container(&["A.B"]);
        let from_tag: GameplayTagQuery = GameplayTag::new("A").into();
        let from_container: GameplayTagQuery = container(&["A"]).into();

        assert!(from_tag.matches(&tags));
        assert!(from_container.matches(&tags));

        assert_eq!(GameplayTagQuery::empty().describe(), "Empty()");
        assert_eq!(
            GameplayTagQuery::all([
                GameplayTagQuery::match_tag("A.B"),
                GameplayTagQuery::any([GameplayTagQuery::match_tag_exact("X")]),
            ])
            .describe(),
            "All(Tag(A.B), Any(TagExact(X)))"
        );
        assert_eq!(
            GameplayTagQuery::match_all_tags([GameplayTag::new("A"), GameplayTag::new("B")])
                .describe(),
            "AllTags(A, B)"
        );
        assert_eq!(
            GameplayTagQuery::match_no_tags([GameplayTag::new("X")]).describe(),
            "None(Tag(X))"
        );

        let query = GameplayTagQuery::match_tag("A.B");
        assert_eq!(query.to_string(), query.describe());
    }
}
