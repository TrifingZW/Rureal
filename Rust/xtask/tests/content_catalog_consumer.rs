//! Standalone `rustc` consumer for the cooked catalog probe. Only the fixture runner sets
//! `RUREAL_CATALOG_ROOT` and selects a phase. Ordinary Cargo tests need no captured files.

#[cfg(not(test))]
mod probe {
    use std::fmt::Write as _;

    // Use prior *generated* IDs for negative lookups. In particular a renamed channel may
    // legitimately reuse the slot that was assigned to its predecessor.
    #[allow(dead_code)]
    mod baseline {
        include!(concat!(env!("RUREAL_CATALOG_ROOT"), "/baseline/catalogs.rs"));
    }
    #[cfg(any(catalog_add, catalog_rename, catalog_delete))]
    #[allow(dead_code)]
    mod add {
        include!(concat!(env!("RUREAL_CATALOG_ROOT"), "/add/catalogs.rs"));
    }
    #[cfg(any(catalog_rename, catalog_delete))]
    #[allow(dead_code)]
    mod rename {
        include!(concat!(env!("RUREAL_CATALOG_ROOT"), "/rename/catalogs.rs"));
    }
    #[cfg(catalog_delete)]
    #[allow(dead_code)]
    mod delete {
        include!(concat!(env!("RUREAL_CATALOG_ROOT"), "/delete/catalogs.rs"));
    }

    #[cfg(catalog_add)]
    use add as current;
    #[cfg(catalog_baseline)]
    use baseline as current;
    #[cfg(catalog_delete)]
    use delete as current;
    #[cfg(catalog_rename)]
    use rename as current;

    // Each included module defines its own nominal Rust types. Check those types, the
    // two query spaces and the tag accessor at the call site, not by parsing Rust text.
    macro_rules! append {
        ($plan:ident, $state:literal, $source:ident, $tag:ident, $object:ident, $trace:ident, $profile:ident) => {{
            use $source::{collision, gameplay_tags};
            let tag: gameplay_tags::GameplayTagId = gameplay_tags::$tag;
            let object: collision::CollisionChannel = collision::$object;
            let trace: collision::CollisionChannel = collision::$trace;
            let profile: collision::CollisionProfileId = collision::$profile;
            let collision::CollisionQuery::Object(object_query) = object.query else {
                panic!("{} is not an object channel", object.name);
            };
            let collision::CollisionQuery::Trace(trace_query) = trace.query else {
                panic!("{} is not a trace channel", trace.name);
            };
            write!(
                $plan,
                "+{}:{}:{}:{}:{}:{}:{}:{}:{}",
                $state,
                tag.as_str(),
                object.name,
                object.channel,
                object_query,
                trace.name,
                trace.channel,
                trace_query,
                profile.0,
            )
            .unwrap();
        }};
    }

    pub fn plan() -> String {
        #[cfg(catalog_baseline)]
        let mut plan = String::from("baseline");
        #[cfg(catalog_add)]
        let mut plan = String::from("add");
        #[cfg(catalog_rename)]
        let mut plan = String::from("rename");
        #[cfg(catalog_delete)]
        let mut plan = String::from("delete");
        append!(
            plan,
            "live",
            current,
            TAG_RUREAL_CATALOG_KEEP,
            CHANNEL_RUREALCATALOGKEEPOBJECT,
            CHANNEL_RUREALCATALOGKEEPTRACE,
            PROFILE_RUREALCATALOGKEEPPROFILE
        );
        // Negative builds explicitly ask the current module for each retired symbol.
        #[cfg(any(catalog_baseline, catalog_add, catalog_check_old))]
        append!(
            plan,
            "live",
            current,
            TAG_RUREAL_CATALOG_OLD,
            CHANNEL_RUREALCATALOGOLDOBJECT,
            CHANNEL_RUREALCATALOGOLDTRACE,
            PROFILE_RUREALCATALOGOLDPROFILE
        );
        #[cfg(any(catalog_rename, catalog_delete))]
        append!(
            plan,
            "retired",
            add,
            TAG_RUREAL_CATALOG_OLD,
            CHANNEL_RUREALCATALOGOLDOBJECT,
            CHANNEL_RUREALCATALOGOLDTRACE,
            PROFILE_RUREALCATALOGOLDPROFILE
        );
        #[cfg(not(catalog_baseline))]
        append!(
            plan,
            "live",
            current,
            TAG_RUREAL_CATALOG_ADDED,
            CHANNEL_RUREALCATALOGADDEDOBJECT,
            CHANNEL_RUREALCATALOGADDEDTRACE,
            PROFILE_RUREALCATALOGADDEDPROFILE
        );
        #[cfg(any(catalog_rename, catalog_check_new))]
        append!(
            plan,
            "live",
            current,
            TAG_RUREAL_CATALOG_NEW,
            CHANNEL_RUREALCATALOGNEWOBJECT,
            CHANNEL_RUREALCATALOGNEWTRACE,
            PROFILE_RUREALCATALOGNEWPROFILE
        );
        #[cfg(catalog_delete)]
        append!(
            plan,
            "retired",
            rename,
            TAG_RUREAL_CATALOG_NEW,
            CHANNEL_RUREALCATALOGNEWOBJECT,
            CHANNEL_RUREALCATALOGNEWTRACE,
            PROFILE_RUREALCATALOGNEWPROFILE
        );
        plan
    }
}

#[cfg(not(test))]
fn main() -> std::io::Result<()> {
    use std::io::Write as _;
    let output = std::env::args_os().nth(1).expect("expected a new query plan path");
    std::fs::File::create_new(output)?.write_all(probe::plan().as_bytes())
}
