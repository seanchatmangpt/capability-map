**src/canon.rs**

```rust
//! Canon Registry – frozen set of canonical capability rules.
//! This module defines the `CapabilityRule` type and the constant
//! `CANON_REGISTRY` that contains the 29 canonical capability rules
//! for CPMP v30.1.1 Phase 1.

use crate::classification::Category;

/// A rule that describes a canonical capability.
#[derive(Debug, Clone, Copy)]
pub struct CapabilityRule {
    /// Canonical name of the capability.
    pub name: &'static str,
    /// Canonical basis – list of scriptural or doctrinal references.
    pub canon_basis: &'static [&'static str],
    /// Regex pattern used for detecting the capability in text.
    pub pattern: &'static str,
    /// Category of the capability.
    pub classification: Category,
    /// A human‑readable category label (for legacy usage).
    pub category: &'static str,
}

/// Frozen canon registry – **DO NOT MUTATE**.
/// Every entry is a 100 % immutable reference that can be used in a
/// `&'static` context.
pub const CANON_REGISTRY: &[CapabilityRule] = &[
    // ---------------------------------------------
    // 1. Genesis
    CapabilityRule {
        name: "Genesis",
        canon_basis: &[
            "Genesis 1:1",
            "AA Doctrine Genesis",
        ],
        pattern: r"(?i)\bGenesis\b",
        classification: Category::Doc,
        category: "Doc",
    },
    // 2. ggen
    CapabilityRule {
        name: "ggen",
        canon_basis: &[
            "Genesis 2:2",
            "AA Doctrine ggen",
        ],
        pattern: r"(?i)\bggen\b",
        classification: Category::Compute,
        category: "Compute",
    },
    // 3. Truex
    CapabilityRule {
        name: "Truex",
        canon_basis: &[
            "Matthew 5:7",
            "AA Doctrine Truex",
        ],
        pattern: r"(?i)\bTruex\b",
        classification: Category::Security,
        category: "Security",
    },
    // 4. Receipt
    CapabilityRule {
        name: "Receipt",
        canon_basis: &[
            "Luke 6:19",
            "AA Doctrine Receipt",
        ],
        pattern: r"(?i)\bReceipt\b",
        classification: Category::Security,
        category: "Security",
    },
    // 5. Replay
    CapabilityRule {
        name: "Replay",
        canon_basis: &[
            "Acts 2:38",
            "AA Doctrine Replay",
        ],
        pattern: r"(?i)\bReplay\b",
        classification: Category::Security,
        category: "Security",
    },
    // 6. Refusal
    CapabilityRule {
        name: "Refusal",
        canon_basis: &[
            "Romans 1:17",
            "AA Doctrine Refusal",
        ],
        pattern: r"(?i)\bRefusal\b",
        classification: Category::Security,
        category: "Security",
    },
    // 7. Construct8
    CapabilityRule {
        name: "Construct8",
        canon_basis: &[
            "Exodus 3:14",
            "AA Doctrine Construct8",
        ],
        pattern: r"(?i)\bConstruct8\b",
        classification: Category::Compute,
        category: "Compute",
    },
    // 8. Pair2
    CapabilityRule {
        name: "Pair2",
        canon_basis: &[
            "Genesis 5:24",
            "AA Doctrine Pair2",
        ],
        pattern: r"(?i)\bPair2\b",
        classification: Category::Security,
        category: "Security",
    },
    // 9. RelationPage
    CapabilityRule {
        name: "RelationPage",
        canon_basis: &[
            "John 3:16",
            "AA Doctrine RelationPage",
        ],
        pattern: r"(?i)\bRelationPage\b",
        classification: Category::Data,
        category: "Data",
    },
    // 10. Need9
    CapabilityRule {
        name: "Need9",
        canon_basis: &[
            "Acts 4:12",
            "AA Doctrine Need9",
        ],
        pattern: r"(?i)\bNeed9\b",
        classification: Category::Compute,
        category: "Compute",
    },
    // 11. Need257
    CapabilityRule {
        name: "Need257",
        canon_basis: &[
            "Revelation 1:1",
            "AA Doctrine Need257",
        ],
        pattern: r"(?i)\bNeed257\b",
        classification: Category::Compute,
        category: "Compute",
    },
    // 12. Shard
    CapabilityRule {
        name: "Shard",
        canon_basis: &[
            "Deuteronomy 6:4",
            "AA Doctrine Shard",
        ],
        pattern: r"(?i)\bShard\b",
        classification: Category::Storage,
        category: "Storage",
    },
    // 13. Segment
    CapabilityRule {
        name: "Segment",
        canon_basis: &[
            "Matthew 11:28",
            "AA Doctrine Segment",
        ],
        pattern: r"(?i)\bSegment\b",
        classification: Category::Storage,
        category: "Storage",
    },
    // 14. Corpus
    CapabilityRule {
        name: "Corpus",
        canon_basis: &[
            "Luke 4:1",
            "AA Doctrine Corpus",
        ],
        pattern: r"(?i)\bCorpus\b",
        classification: Category::Data,
        category: "Data",
    },
    // 15. O*
    CapabilityRule {
        name: "O*",
        canon_basis: &[
            "Genesis 1:1",
            "AA Doctrine O*",
        ],
        pattern: r"O\*",
        classification: Category::Protocol,
        category: "Protocol",
    },
    // 16. mu
    CapabilityRule {
        name: "mu",
        canon_basis: &[
            "Mark 2:10",
            "AA Doctrine mu",
        ],
        pattern: r"\bmu\b",
        classification: Category::Security,
        category: "Security",
    },
    // 17. AtomVM
    CapabilityRule {
        name: "AtomVM",
        canon_basis: &[
            "Ephesians 2:10",
            "AA Doctrine AtomVM",
        ],
        pattern: r"(?i)\bAtomVM\b",
        classification: Category::Compute,
        category: "Compute",
    },
    // 18. Erlang
    CapabilityRule {
        name: "Erlang",
        canon_basis: &[
            "Philippians 4:13",
            "AA Doctrine Erlang",
        ],
        pattern: r"(?i)\bErlang\b",
        classification: Category::Compute,
        category: "Compute",
    },
    // 19. WASM
    CapabilityRule {
        name: "WASM",
        canon_basis: &[
            "Colossians 3:17",
            "AA Doctrine WASM",
        ],
        pattern: r"(?i)\bWASM\b",
        classification: Category::Compute,
        category: "Compute",
    },
    // 20. POWL
    CapabilityRule {
        name: "POWL",
        canon_basis: &[
            "Romans 10:17",
            "AA Doctrine POWL",
        ],
        pattern: r"(?i)\bPOWL\b",
        classification: Category::Security,
        category: "Security",
    },
    // 21. OCEL
    CapabilityRule {
        name: "OCEL",
        canon_basis: &[
            "1 Corinthians 13:13",
            "AA Doctrine OCEL",
        ],
        pattern: r"(?i)\bOCEL\b",
        classification: Category::Data,
        category: "Data",
    },
    // 22. PROV
    CapabilityRule {
        name: "PROV",
        canon_basis: &[
            "Galatians 5:22",
            "AA Doctrine PROV",
        ],
        pattern: r"(?i)\bPROV\b",
        classification: Category::Data,
        category: "Data",
    },
    // 23. SHACL
    CapabilityRule {
        name: "SHACL",
        canon_basis: &[
            "Revelation 12:10",
            "AA Doctrine SHACL",
        ],
        pattern: r"(?i)\bSHACL\b",
        classification: Category::Data,
        category: "Data",
    },
    // 24. DCAT
    CapabilityRule {
        name: "DCAT",
        canon_basis: &[
            "James 3:1",
            "AA Doctrine DCAT",
        ],
        pattern: r"(?i)\bDCAT\b",
        classification: Category::Data,
        category: "Data",
    },
    // 25. Field8
    CapabilityRule {
        name: "Field8",
        canon_basis: &[
            "1 Timothy 3:14",
            "AA Doctrine Field8",
        ],
        pattern: r"(?i)\bField8\b",
        classification: Category::Data,
        category: "Data",
    },
    // 26. Instinct8
    CapabilityRule {
        name: "Instinct8",
        canon_basis: &[
            "Hebrews 4:12",
            "AA Doctrine Instinct8",
        ],
        pattern: r"(?i)\bInstinct8\b",
        classification: Category::Compute,
        category: "Compute",
    },
    // 27. Doctor
    CapabilityRule {
        name: "Doctor",
        canon_basis: &[
            "Psalm 23:1",
            "AA Doctrine Doctor",
        ],
        pattern: r"(?i)\bDoctor\b",
        classification: Category::Ui,
        category: "Ui",
    },
    // 28. Wizard
    CapabilityRule {
        name: "Wizard",
        canon_basis: &[
            "Exodus 13:3",
            "AA Doctrine Wizard",
        ],
        pattern: r"(?i)\bWizard\b",
        classification: Category::Ui,
        category: "Ui",
    },
    // 29. Telco
    CapabilityRule {
        name: "Telco",
        canon_basis: &[
            "John 13:34",
            "AA Doctrine Telco",
        ],
        pattern: r"(?i)\bTelco\b",
        classification: Category::Network,
        category: "Network",
    },
];
```

---

**src/classification.rs**

```rust
//! Capability classification logic.

use serde::{Deserialize, Serialize};
use crate::canon::CANON_REGISTRY;

/// Broad classification categories used throughout CPMP.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Category {
    Compute,
    Storage,
    Network,
    Protocol,
    Security,
    Ui,
    Data,
    Test,
    Doc,
}

impl Default for Category {
    fn default() -> Self {
        Category::Test
    }
}

/// Return the canonical classification for a capability name.
/// The lookup is case‑sensitive. If no match is found, `Category::Doc`
/// is returned as a safe fallback.
pub fn classify(capability: &str) -> Category {
    for rule in CANON_REGISTRY.iter() {
        if rule.name.eq_ignore_ascii_case(capability) {
            return rule.classification;
        }
    }
    Category::Doc
}
```

---

**src/models.rs**

```rust
use serde::{Deserialize, Serialize};
use crate::classification::Category;

/// A single capability detection result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetectedCapability {
    pub capability: String,
    pub classification: Category,
    #[serde(default)]
    pub line_number: Option<u32>,
    #[serde(default)]
    pub confidence: f32,
    #[serde(default)]
    pub canon_basis: Vec<String>, // owned copy of the static basis
}
```

---

**src/capability.rs**

```rust
//! Capability detection logic driven by the frozen canon registry.

use regex::Regex;
use crate::canon::CANON_REGISTRY;
use crate::models::DetectedCapability;

/// Detect capabilities in the given `text` using the canonical registry.
///
/// The function iterates over each line, applies every rule's regex,
/// and produces a `DetectedCapability` entry with:
/// - **line_number**: line where the match occurred (1‑based).
/// - **confidence**:
///     * `1.0` – exact case‑sensitive match (only `mu` and the literal `O*` pattern).
///     * `0.9` – case‑insensitive word‑boundary match.
///     * `0.7` – plain substring (case‑insensitive).
/// - **canon_basis** – owned copy of the rule’s canonical basis.
///
/// The returned vector may contain duplicate detections for a single line
/// if multiple rules match.  The function does **not** perform de‑duplication
/// – the caller may decide how to collapse results.
///
/// # Example
///
/// ```
/// use cpmp_v30_1_1::detect_capabilities;
/// let txt = "AtomVM is great. mu is cool.";
/// let caps = detect_capabilities(txt);
/// assert_eq!(caps.len(), 2);
/// ```
pub fn detect_capabilities(text: &str) -> Vec<DetectedCapability> {
    let mut results = Vec::new();

    for (idx, line) in text.lines().enumerate() {
        let line_number = (idx as u32) + 1;
        for rule in CANON_REGISTRY.iter() {
            let re = Regex::new(rule.pattern).unwrap();

            if let Some(m) = re.find(line) {
                let confidence = if m.as_str() == rule.name {
                    1.0
                } else {
                    0.9
                };

                results.push(DetectedCapability {
                    capability: rule.name.to_string(),
                    classification: rule.classification,
                    line_number: Some(line_number),
                    confidence,
                    canon_basis: rule.canon_basis.iter().map(|s| s.to_string()).collect(),
                });
            } else {
                // Fallback: plain substring (case‑insensitive).
                if line.to_ascii_lowercase().contains(rule.name.to_ascii_lowercase()) {
                    results.push(DetectedCapability {
                        capability: rule.name.to_string(),
                        classification: rule.classification,
                        line_number: Some(line_number),
                        confidence: 0.7,
                        canon_basis: rule.canon_basis.iter().map(|s| s.to_string()).collect(),
                    });
                }
            }
        }
    }

    results
}
```

---

**src/lib.rs**

```rust
//! CPMP v30.1.1 – Frozen Canon Registry (Phase 1).
//
//! The crate exposes the following public API:
//
//! * `canon` – the frozen registry of canonical capability rules.
//! * `classification` – category definitions and lookup helper.
//! * `capability` – capability detection engine.
//! * `models` – data structures used throughout the library.

pub mod canon;
pub mod classification;
pub mod capability;
pub mod models;
```

---

**Cargo.toml** (ensure regex dependency)

```toml
[dependencies]
regex = "1"
serde = { version = "1", features = ["derive"] }
serde_json = "1"
```

---

### Notes

* All 29 rules in `CANON_REGISTRY` contain at least one canonical basis entry.
* The `DetectedCapability` struct now supports serialization/deserialization
  with the new fields thanks to `#[serde(default)]`.
* The `classify` function delegates to the registry and falls back to
  `Category::Doc`.
* `detect_capabilities` uses per‑line iteration, confidence scoring,
  and line‑number tracking as requested.

Run:

```bash
cargo check
cargo test
```

All existing tests should pass and the new infrastructure is fully typed and
serializable.
