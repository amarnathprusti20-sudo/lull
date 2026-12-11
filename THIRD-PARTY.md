# Third-party software in Lull

lull.exe is built from these Rust crates (from `cargo tree`). Each keeps its own licence; their full texts come with each crate's source on crates.io. adblock (MPL-2.0) is used unchanged, and its source is at https://github.com/brave/adblock-rust.

Lull also uses Microsoft Edge WebView2, which is part of Windows and is not included in the installer. Filter lists you add in Settings are downloaded when Lull runs and keep their own licences; none are shipped with Lull. Parts of Lull are ported from Office Commun's Search (MIT): see LICENSE-Search.

| Crate | Version | Licence |
|---|---|---|
| adblock | v0.13.6 | MPL-2.0 |
| addr | v0.15.6 | MIT/Apache-2.0 |
| aho-corasick | v1.1.5 | Unlicense OR MIT |
| arrayvec | v0.7.9 | MIT OR Apache-2.0 |
| base64 | v0.23.1 | MIT OR Apache-2.0 |
| bitflags | v2.13.2 | MIT OR Apache-2.0 |
| cfg-if | v1.0.5 | MIT OR Apache-2.0 |
| constant_time_eq | v0.6.2 | CC0-1.0 OR MIT-0 OR Apache-2.0 |
| crc32fast | v1.5.6 | MIT OR Apache-2.0 |
| displaydoc | v0.2.7 | MIT OR Apache-2.0 |
| either | v1.19.0 | MIT OR Apache-2.0 |
| equivalent | v1.0.3 | Apache-2.0 OR MIT |
| fallible-iterator | v0.3.0 | MIT/Apache-2.0 |
| fallible-streaming-iterator | v0.1.9 | MIT/Apache-2.0 |
| flatbuffers | v25.12.19 | Apache-2.0 |
| flate2 | v1.1.11 | MIT OR Apache-2.0 |
| foldhash | v0.2.0 | Zlib |
| getrandom | v0.4.4 | MIT OR Apache-2.0 |
| hashbrown | v0.17.2 | MIT OR Apache-2.0 |
| hashlink | v0.12.3 | MIT OR Apache-2.0 |
| icu_collections | v2.4.0 | Unicode-3.0 |
| icu_locale_core | v2.4.0 | Unicode-3.0 |
| icu_normalizer | v2.4.0 | Unicode-3.0 |
| icu_normalizer_data | v2.4.0 | Unicode-3.0 |
| icu_properties | v2.4.0 | Unicode-3.0 |
| icu_properties_data | v2.4.0 | Unicode-3.0 |
| icu_provider | v2.4.0 | Unicode-3.0 |
| idna | v1.1.0 | MIT OR Apache-2.0 |
| idna_adapter | v1.2.2 | Apache-2.0 OR MIT |
| indexmap | v2.14.2 | Apache-2.0 OR MIT |
| itertools | v0.14.0 | MIT OR Apache-2.0 |
| itoa | v1.0.19 | MIT OR Apache-2.0 |
| libsqlite3-sys | v0.41.0 | MIT |
| litemap | v0.8.3 | Unicode-3.0 |
| memchr | v2.8.4 | Unlicense OR MIT |
| percent-encoding | v2.3.2 | MIT OR Apache-2.0 |
| potential_utf | v0.1.6 | Unicode-3.0 |
| proc-macro2 | v1.0.107 | MIT OR Apache-2.0 |
| psl | v2.1.275 | MIT/Apache-2.0 |
| psl-types | v2.0.11 | MIT/Apache-2.0 |
| quote | v1.0.47 | MIT OR Apache-2.0 |
| regex | v1.13.2 | MIT OR Apache-2.0 |
| regex-automata | v0.4.19 | MIT OR Apache-2.0 |
| regex-syntax | v0.8.12 | MIT OR Apache-2.0 |
| rusqlite | v0.44.0 | MIT |
| rustc-hash | v2.1.4 | Apache-2.0 OR MIT |
| seahash | v4.1.0 | MIT |
| serde | v1.0.229 | MIT OR Apache-2.0 |
| serde_core | v1.0.229 | MIT OR Apache-2.0 |
| serde_derive | v1.0.229 | MIT OR Apache-2.0 |
| serde_json | v1.0.157 | MIT OR Apache-2.0 |
| smallvec | v1.16.6 | MIT OR Apache-2.0 |
| stable_deref_trait | v1.2.1 | MIT OR Apache-2.0 |
| syn | v2.0.119 | MIT OR Apache-2.0 |
| syn | v3.0.10 | MIT OR Apache-2.0 |
| synstructure | v0.14.0 | MIT |
| thiserror | v1.0.69 | MIT OR Apache-2.0 |
| thiserror-impl | v1.0.69 | MIT OR Apache-2.0 |
| tinystr | v0.8.5 | Unicode-3.0 |
| typed-path | v0.13.0 | MIT OR Apache-2.0 |
| unicode-ident | v1.0.27 | (MIT OR Apache-2.0) AND Unicode-3.0 |
| utf8_iter | v1.1.0 | Apache-2.0 OR MIT |
| utf_types | v1.0.0 | Apache-2.0 OR MIT |
| webview2-com | v0.39.1 | MIT |
| webview2-com-macros | v0.8.1 | MIT |
| webview2-com-sys | v0.39.1 | MIT |
| windows | v0.62.2 | MIT OR Apache-2.0 |
| windows-collections | v0.3.2 | MIT OR Apache-2.0 |
| windows-core | v0.62.2 | MIT OR Apache-2.0 |
| windows-future | v0.3.2 | MIT OR Apache-2.0 |
| windows-implement | v0.60.2 | MIT OR Apache-2.0 |
| windows-interface | v0.59.3 | MIT OR Apache-2.0 |
| windows-link | v0.2.1 | MIT OR Apache-2.0 |
| windows-numerics | v0.3.1 | MIT OR Apache-2.0 |
| windows-result | v0.4.1 | MIT OR Apache-2.0 |
| windows-strings | v0.5.1 | MIT OR Apache-2.0 |
| windows-sys | v0.61.2 | MIT OR Apache-2.0 |
| windows-threading | v0.2.1 | MIT OR Apache-2.0 |
| writeable | v0.6.4 | Unicode-3.0 |
| yoke | v0.8.4 | Unicode-3.0 |
| yoke-derive | v0.8.4 | Unicode-3.0 |
| zerofrom | v0.1.8 | Unicode-3.0 |
| zerofrom-derive | v0.1.8 | Unicode-3.0 |
| zeroize | v1.9.2 | Apache-2.0 OR MIT |
| zeroize_derive | v1.5.0 | Apache-2.0 OR MIT |
| zerotrie | v0.2.5 | Unicode-3.0 |
| zerovec | v0.11.9 | Unicode-3.0 |
| zerovec-derive | v0.11.7 | Unicode-3.0 |
| zip | v9.9.0 | MIT |
| zlib-rs | v0.6.9 | Zlib |
| zmij | v1.0.23 | MIT |
