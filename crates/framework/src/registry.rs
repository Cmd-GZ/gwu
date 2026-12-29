use std::any::{Any, TypeId};
use std::collections::{BTreeMap, btree_map::Entry};

use crate::vocabulary::Vocabulary;
use crate::{Core, Defaults, Function, Grammar, Mode, Room, Ruleset};

// 中间表示只在模块交接时擦除类型，整条轨迹的求值仍由具体模块完成。
type Parse<F> = dyn Fn(&str, &BTreeMap<String, F>) -> Result<Box<dyn Any>, String>;
type Evaluate<C, O> = dyn Fn(&C, Box<dyn Any>) -> Result<O, String>;

struct Parser<F> {
    output: TypeId,
    grammar: Grammar,
    parse: Box<Parse<F>>,
}

struct Evaluator<C, O> {
    input: TypeId,
    evaluate: Box<Evaluate<C, O>>,
}

/// C 是房间提供的求值上下文，O 是结果，F 是函数包里单个函数的可调用类型。
/// 模块应保持无状态。注册表借给房间期间无法替换其中的模块。
pub struct Registry<C, O, F> {
    parsers: BTreeMap<String, Parser<F>>,
    evaluators: BTreeMap<String, Evaluator<C, O>>,
    packs: BTreeMap<String, Vec<Function<F>>>,
}

impl<C, O, F> Default for Registry<C, O, F> {
    fn default() -> Self {
        Self {
            parsers: BTreeMap::new(),
            evaluators: BTreeMap::new(),
            packs: BTreeMap::new(),
        }
    }
}

fn register<T>(
    table: &mut BTreeMap<String, T>,
    kind: &str,
    id: &str,
    item: T,
) -> Result<(), String> {
    if id.trim().is_empty() {
        return Err(format!("{kind} ID 为空"));
    }
    match table.entry(id.into()) {
        Entry::Occupied(_) => Err(format!("{kind}「{id}」重复注册")),
        Entry::Vacant(slot) => {
            slot.insert(item);
            Ok(())
        }
    }
}

impl<C, O, F: Clone> Registry<C, O, F> {
    /// 从解析函数的实际返回类型取得接口标识。
    pub fn register_parser<T: 'static>(
        &mut self,
        id: &str,
        grammar: Grammar,
        parse: impl Fn(&str, &BTreeMap<String, F>) -> Result<T, String> + 'static,
    ) -> Result<(), String> {
        let parser = Parser {
            output: TypeId::of::<T>(),
            grammar,
            parse: Box::new(move |text, functions| Ok(Box::new(parse(text, functions)?))),
        };
        register(&mut self.parsers, "解析器", id, parser)
    }

    pub fn register_evaluator<T: 'static>(
        &mut self,
        id: &str,
        evaluate: impl Fn(&C, T) -> Result<O, String> + 'static,
    ) -> Result<(), String> {
        let evaluator = Evaluator {
            input: TypeId::of::<T>(),
            evaluate: Box::new(move |context, parsed| {
                let value = parsed.downcast::<T>().map_err(|_| "模块绑定类型不一致")?;
                evaluate(context, *value)
            }),
        };
        register(&mut self.evaluators, "求值器", id, evaluator)
    }

    pub fn register_pack(&mut self, id: &str, functions: Vec<Function<F>>) -> Result<(), String> {
        register(&mut self.packs, "函数包", id, functions)
    }

    /// 先校验 Core 声明的全部管线，再应用首局规则。
    pub fn open(
        &self,
        core: &Core,
        defaults: &Defaults,
        rules: &Ruleset,
        context: C,
    ) -> Result<Room<'_, C, O, F>, String> {
        if core.id.trim().is_empty() || core.modes.is_empty() {
            return Err("Core 需要标识和至少一种模式".into());
        }
        let mut modes = BTreeMap::new();
        for mode in &core.modes {
            let path = format!("Core「{}」模式「{}」", core.id, mode.id);
            if mode.id.is_empty()
                || mode.id.contains(char::is_whitespace)
                || mode.title.trim().is_empty()
            {
                return Err(format!("{path}的标识或标题无效"));
            }
            if modes.contains_key(&mode.id) {
                return Err(format!("{path}重复声明"));
            }
            let binding = self
                .bind(mode, defaults)
                .map_err(|err| format!("{path}，{err}"))?;
            modes.insert(mode.id.clone(), binding);
        }
        Room::new(modes, rules, context)
    }

    fn bind(&self, mode: &Mode, defaults: &Defaults) -> Result<Binding<'_, C, O, F>, String> {
        let parser_id = mode
            .parser
            .as_ref()
            .or(defaults.parser.as_ref())
            .ok_or("未指定解析器，默认清单也没有解析器")?;
        let parser = self
            .parsers
            .get(parser_id)
            .ok_or_else(|| format!("找不到解析器「{parser_id}」"))?;
        let evaluator = self
            .evaluators
            .get(&mode.evaluator)
            .ok_or_else(|| format!("找不到求值器「{}」", mode.evaluator))?;
        if parser.output != evaluator.input {
            return Err(format!(
                "解析器「{parser_id}」和求值器「{}」接口不匹配",
                mode.evaluator
            ));
        }

        let mut packs = Vec::new();
        for id in mode.packs.as_ref().unwrap_or(&defaults.packs) {
            let functions = self
                .packs
                .get(id)
                .ok_or_else(|| format!("找不到函数包「{id}」"))?;
            packs.push((id.as_str(), functions.as_slice()));
        }
        let vocabulary = Vocabulary::bind(&parser.grammar, &packs, &mode.required_functions)
            .map_err(|err| format!("解析器「{parser_id}」，{err}"))?;
        Ok(Binding {
            title: mode.title.clone(),
            parse: parser.parse.as_ref(),
            evaluate: evaluator.evaluate.as_ref(),
            vocabulary,
        })
    }
}

pub(crate) struct Binding<'a, C, O, F> {
    pub title: String,
    pub parse: &'a Parse<F>,
    pub evaluate: &'a Evaluate<C, O>,
    pub vocabulary: Vocabulary<F>,
}
