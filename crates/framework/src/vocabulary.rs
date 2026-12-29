use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Associativity {
    Left,
    Right,
    NonAssoc,
}

/// 记法描述一个函数可以怎样书写。具体分词和分组仍由 Parser 决定。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fixity {
    Atom,
    Call,
    Prefix(u8),
    Infix(u8, Associativity),
    Postfix(u8),
    Circumfix(String),
}

/// 规则可以选择一种语法位置，不必复制所选运算符的优先级。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Position {
    Atom,
    Call,
    Prefix,
    Infix,
    Postfix,
    Circumfix,
}

impl Fixity {
    pub fn position(&self) -> Position {
        match self {
            Self::Atom => Position::Atom,
            Self::Call => Position::Call,
            Self::Prefix(_) => Position::Prefix,
            Self::Infix(..) => Position::Infix,
            Self::Postfix(_) => Position::Postfix,
            Self::Circumfix(_) => Position::Circumfix,
        }
    }

    fn accepts(&self, arity: u8) -> bool {
        match self {
            Self::Atom => arity == 0,
            Self::Call => true,
            Self::Infix(..) => arity == 2,
            Self::Prefix(_) | Self::Postfix(_) | Self::Circumfix(_) => arity == 1,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Symbol {
    pub text: String,
    pub usage: String,
    pub description: String,
    /// 旧式解析器自行解释基础语法与具名函数，不需要声明位置。
    pub fixity: Option<Fixity>,
}

impl Symbol {
    pub fn new(text: &str, usage: &str, description: &str) -> Self {
        Self {
            text: text.into(),
            usage: usage.into(),
            description: description.into(),
            fixity: None,
        }
    }

    pub fn with_fixity(mut self, fixity: Fixity) -> Self {
        self.fixity = Some(fixity);
        self
    }
}

#[derive(Clone, Debug)]
pub struct Function<F> {
    pub id: String,
    pub arity: u8,
    pub symbols: Vec<Symbol>,
    pub apply: F,
}

/// 提供给声明式解析器的语法数据，不含函数实现。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spelling {
    pub function: String,
    pub arity: u8,
    pub text: String,
    pub fixity: Fixity,
}

/// 禁用记法仍占据词法边界，防止一个长运算符被解释成两个短运算符。
/// 保留项只提供拼写和位置，不暴露函数 ID、实现或输入提示。
pub struct ParserTable<'a> {
    pub active: &'a [Spelling],
    pub reserved: &'a [(String, Fixity)],
}

/// 求值器按稳定 ID 查找本局仍有可用记法的实现。
#[derive(Clone, Debug)]
pub struct Implementation<F> {
    pub arity: u8,
    pub apply: F,
}

#[derive(Clone, Debug)]
pub struct Grammar {
    pub symbols: Vec<Symbol>,
    pub valid_function_name: fn(&str) -> bool,
}

#[derive(Clone, Debug)]
pub struct ModeRules {
    pub id: String,
    pub disabled_functions: Vec<String>,
    pub disabled_symbols: Vec<String>,
    pub disabled_forms: Vec<(String, Position)>,
}

impl ModeRules {
    pub fn new(id: &str) -> Self {
        Self {
            id: id.into(),
            disabled_functions: Vec::new(),
            disabled_symbols: Vec::new(),
            disabled_forms: Vec::new(),
        }
    }
}

#[derive(Debug)]
pub(crate) struct Vocabulary<F> {
    builtins: Vec<Symbol>,
    functions: Vec<Function<F>>,
    required: BTreeSet<String>,
}

#[derive(Debug)]
pub(crate) struct Effective<F> {
    pub symbols: Vec<Symbol>,
    // 旧接口只接受未指定位置的具名一元函数。
    pub functions: BTreeMap<String, F>,
    pub spellings: Vec<Spelling>,
    pub reserved: Vec<(String, Fixity)>,
    pub by_id: BTreeMap<String, Implementation<F>>,
}

impl<F> Effective<F> {
    pub fn parser_table(&self) -> ParserTable<'_> {
        ParserTable {
            active: &self.spellings,
            reserved: &self.reserved,
        }
    }
}

impl<F: Clone> Vocabulary<F> {
    pub fn bind(
        grammar: &Grammar,
        packs: &[(&str, &[Function<F>])],
        required: &[String],
        declared: bool,
    ) -> Result<Self, String> {
        let mut owners = BTreeMap::new();
        for symbol in &grammar.symbols {
            if symbol.text.trim().is_empty() {
                return Err("基础语法的记法不能为空".into());
            }
            if owners.insert(&symbol.text, "基础语法".to_owned()).is_some() {
                return Err(format!("基础语法重复声明记法「{}」", symbol.text));
            }
        }

        let mut providers = BTreeMap::new();
        let mut selected = BTreeSet::new();
        let mut functions = Vec::new();
        for &(pack, entries) in packs {
            if !selected.insert(pack) {
                return Err(format!("重复指定函数包「{pack}」"));
            }
            for function in entries {
                let id = &function.id;
                if id.trim().is_empty() {
                    return Err(format!("函数包「{pack}」的函数 ID 不能为空"));
                }
                if let Some(other) = providers.insert(id, pack) {
                    return Err(format!(
                        "函数包「{other}」与「{pack}」重复声明函数 ID「{id}」"
                    ));
                }
                let owner = format!("函数包「{pack}」的函数「{id}」");
                if function.symbols.is_empty() {
                    return Err(format!("{owner}未声明任何记法"));
                }
                for symbol in &function.symbols {
                    let text = &symbol.text;
                    if text.trim().is_empty() || !(grammar.valid_function_name)(text) {
                        return Err(format!("{owner}的记法「{text}」不是合法函数名"));
                    }
                    match (&symbol.fixity, declared) {
                        (Some(form), true) => {
                            if !form.accepts(function.arity) {
                                return Err(format!("{owner}的参数个数与记法「{text}」不匹配"));
                            }
                            if let Some(other) = owners.get(text) {
                                return Err(format!(
                                    "记法「{text}」冲突，{other}与{owner}均已声明"
                                ));
                            }
                            // 同形记法能否共存取决于 Parser 的消歧规则。
                        }
                        (None, false) if function.arity == 1 => {
                            if let Some(other) = owners.insert(text, owner.clone()) {
                                return Err(format!(
                                    "记法「{text}」冲突，{other}与{owner}均已声明"
                                ));
                            }
                        }
                        _ => return Err(format!("{owner}的记法「{text}」不符合解析器接口")),
                    }
                }
                functions.push(function.clone());
            }
        }
        for id in required {
            if !providers.contains_key(id) {
                return Err(format!("缺少必需函数「{id}」"));
            }
        }
        Ok(Self {
            builtins: grammar.symbols.clone(),
            functions,
            required: required.iter().cloned().collect(),
        })
    }

    pub fn filter(&self, rules: &ModeRules) -> Result<Effective<F>, String> {
        let mut ids: BTreeSet<_> = rules.disabled_functions.iter().collect();
        let names: BTreeSet<_> = rules.disabled_symbols.iter().collect();
        let mut unknown = names.clone();
        let forms: BTreeSet<_> = rules.disabled_forms.iter().map(|(s, p)| (s, *p)).collect();
        let mut unknown_forms = forms.clone();
        for symbol in &self.builtins {
            if names.contains(&symbol.text) {
                return Err(format!("不能禁用基础语法记法「{}」", symbol.text));
            }
        }

        let mut symbols = self.builtins.clone();
        let mut functions = BTreeMap::new();
        let mut spellings = Vec::new();
        let mut reserved = Vec::new();
        let mut by_id = BTreeMap::new();
        for function in &self.functions {
            let disabled = ids.remove(&function.id);
            let mut available = false;
            for symbol in &function.symbols {
                // 即使按 ID 禁用了函数，也要识别同时被禁用的别名。
                unknown.remove(&symbol.text);
                let blocked = symbol.fixity.as_ref().is_some_and(|fixity| {
                    let key = (&symbol.text, fixity.position());
                    unknown_forms.remove(&key);
                    forms.contains(&key)
                });
                if names.contains(&symbol.text) || disabled || blocked {
                    if let Some(fixity) = &symbol.fixity {
                        reserved.push((symbol.text.clone(), fixity.clone()));
                    }
                    continue;
                }
                symbols.push(symbol.clone());
                if let Some(fixity) = &symbol.fixity {
                    spellings.push(Spelling {
                        function: function.id.clone(),
                        arity: function.arity,
                        text: symbol.text.clone(),
                        fixity: fixity.clone(),
                    });
                } else {
                    functions.insert(symbol.text.clone(), function.apply.clone());
                }
                available = true;
            }
            if !available && self.required.contains(&function.id) {
                return Err(format!("必需函数「{}」须保留至少一种记法", function.id));
            }
            if available {
                by_id.insert(
                    function.id.clone(),
                    Implementation {
                        arity: function.arity,
                        apply: function.apply.clone(),
                    },
                );
            }
        }
        if let Some(id) = ids.first() {
            return Err(format!("无法禁用未知函数 ID「{id}」"));
        }
        if let Some(text) = unknown.first() {
            return Err(format!("无法禁用未知记法「{text}」"));
        }
        if let Some((text, position)) = unknown_forms.first() {
            return Err(format!("无法禁用未知记法「{text}」的 {position:?} 位置"));
        }
        Ok(Effective {
            symbols,
            functions,
            spellings,
            reserved,
            by_id,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grammar() -> Grammar {
        Grammar {
            symbols: vec![Symbol::new("z", "z", "变量")],
            valid_function_name: |name| name.chars().all(char::is_alphabetic),
        }
    }

    fn function(id: &str, names: &[&str]) -> Function<String> {
        Function {
            id: id.into(),
            arity: 1,
            symbols: names
                .iter()
                .map(|name| Symbol::new(name, &format!("{name}(z)"), id))
                .collect(),
            apply: id.into(),
        }
    }

    #[test]
    fn conflicts_identify_both_sources() {
        let mut base = grammar();
        base.symbols.push(base.symbols[0].clone());
        assert!(
            Vocabulary::<String>::bind(&base, &[], &[], false)
                .unwrap_err()
                .contains("z")
        );

        let first = [function("length", &["abs"])];
        for (id, name, expected) in [
            ("length", "len", ["甲", "乙", "length"]),
            ("other", "abs", ["甲", "乙", "abs"]),
            ("other", "z", ["基础语法", "乙", "z"]),
        ] {
            let second = [function(id, &[name])];
            let err = Vocabulary::bind(&grammar(), &[("甲", &first), ("乙", &second)], &[], false)
                .unwrap_err();
            assert!(expected.iter().all(|part| err.contains(part)), "{err}");
        }
    }

    #[test]
    fn rejects_invalid_declarations_before_filtering() {
        let mut base = grammar();
        base.symbols[0].text.clear();
        assert!(Vocabulary::<String>::bind(&base, &[], &[], false).is_err());
        let repeated = [("empty", &[][..]), ("empty", &[][..])];
        assert!(Vocabulary::<String>::bind(&grammar(), &repeated, &[], false).is_err());
        for invalid in [
            function(" ", &["abs"]),
            function("length", &[]),
            function("length", &[""]),
            function("length", &["abs", "a1"]),
            function("length", &["abs", "abs"]),
        ] {
            let err =
                Vocabulary::bind(&grammar(), &[("数值", &[invalid])], &[], false).unwrap_err();
            assert!(err.contains("数值"));
        }
        let err =
            Vocabulary::<String>::bind(&grammar(), &[], &["length".into()], false).unwrap_err();
        assert!(err.contains("length"));
    }

    #[test]
    fn filtering_keeps_declarations_and_calls_in_sync() {
        fn texts(table: &Effective<String>) -> Vec<&str> {
            table.symbols.iter().map(|s| s.text.as_str()).collect()
        }

        let pack = [
            function("length", &["len", "abs"]),
            function("sine", &["sin"]),
        ];
        let table = Vocabulary::bind(&grammar(), &[("数值", &pack)], &[], false).unwrap();
        let mut rules = ModeRules::new("普通");
        let original = table.filter(&rules).unwrap();
        assert_eq!(texts(&original), ["z", "len", "abs", "sin"]);
        assert_eq!(original.symbols[1..3], pack[0].symbols);
        assert_eq!(original.functions["len"], "length");

        rules.disabled_symbols.push("len".into());
        let partial = table.filter(&rules).unwrap();
        assert_eq!(texts(&partial), ["z", "abs", "sin"]);
        assert_eq!(
            partial.functions,
            BTreeMap::from([
                ("abs".into(), "length".into()),
                ("sin".into(), "sine".into()),
            ])
        );

        rules.disabled_functions.push("length".into());
        let limited = table.filter(&rules).unwrap();
        assert_eq!(texts(&limited), ["z", "sin"]);
        assert_eq!(
            limited.functions,
            BTreeMap::from([("sin".into(), "sine".into())])
        );

        rules.disabled_symbols.clear();
        assert_eq!(table.filter(&rules).unwrap().functions, limited.functions);
        let restored = table.filter(&ModeRules::new("普通")).unwrap();
        assert_eq!(original.symbols, restored.symbols);
        assert_eq!(original.functions, restored.functions);
    }

    #[test]
    fn required_function_needs_at_least_one_spelling() {
        let pack = [function("length", &["len", "abs"])];
        let table =
            Vocabulary::bind(&grammar(), &[("数值", &pack)], &["length".into()], false).unwrap();
        let mut rules = ModeRules::new("普通");
        rules.disabled_symbols.push("len".into());
        assert_eq!(table.filter(&rules).unwrap().functions["abs"], "length");
        rules.disabled_symbols.push("abs".into());
        assert!(table.filter(&rules).unwrap_err().contains("length"));
        rules.disabled_symbols.clear();
        rules.disabled_functions.push("length".into());
        assert!(table.filter(&rules).unwrap_err().contains("length"));
    }

    #[test]
    fn rules_reject_unknown_ids_and_spellings_and_protect_builtins() {
        let pack = [function("length", &["abs"])];
        let table = Vocabulary::bind(&grammar(), &[("数值", &pack)], &[], false).unwrap();
        let mut rules = ModeRules::new("普通");
        rules.disabled_functions.push("abs".into());
        assert!(table.filter(&rules).unwrap_err().contains("abs"));
        rules.disabled_functions.clear();
        rules.disabled_symbols.push("length".into());
        assert!(table.filter(&rules).unwrap_err().contains("length"));
        rules.disabled_symbols = vec!["z".into()];
        assert!(table.filter(&rules).unwrap_err().contains("基础语法"));
    }
}
