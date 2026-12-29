use std::any::{Any, TypeId};
use std::collections::{BTreeMap, btree_map::Entry};
use std::rc::Rc;

use crate::vocabulary::{Effective, Vocabulary};
use crate::{
    Defaults, Function, Grammar, Implementation, Mode, ModeRules, ParserTable, Pipelines, Plan,
    Ruleset,
};

// 中间表示只在模块交接时擦除类型，求值由具体模块完成。
pub(crate) type Parse<F> = dyn Fn(&str, &BTreeMap<String, F>) -> Result<Box<dyn Any>, String>;
type Prepare<F> = dyn Fn(ParserTable<'_>) -> Result<Rc<Parse<F>>, String>;
type Evaluate<C, O, F> =
    dyn Fn(&C, Box<dyn Any>, &BTreeMap<String, Implementation<F>>) -> Result<O, String>;

enum Input<F> {
    Names(Rc<Parse<F>>),
    Declared(Box<Prepare<F>>),
}

impl<F> Input<F> {
    fn prepare(&self, table: ParserTable<'_>) -> Result<Rc<Parse<F>>, String> {
        match self {
            Self::Names(parse) => Ok(Rc::clone(parse)),
            Self::Declared(prepare) => prepare(table),
        }
    }
}

struct Parser<F> {
    output: TypeId,
    grammar: Grammar,
    input: Input<F>,
}

struct Evaluator<C, O, F> {
    input: TypeId,
    evaluate: Box<Evaluate<C, O, F>>,
}

/// C 是调用方提供的求值上下文，O 是结果，F 是函数包里单个函数的可调用类型。
/// 模块应保持无状态。管线借用注册表期间无法替换其中的模块。
pub struct Registry<C, O, F> {
    parsers: BTreeMap<String, Parser<F>>,
    evaluators: BTreeMap<String, Evaluator<C, O, F>>,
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
            input: Input::Names(Rc::new(move |text, functions| {
                Ok(Box::new(parse(text, functions)?))
            })),
        };
        register(&mut self.parsers, "解析器", id, parser)
    }

    /// 装配时由 Parser 校验整张表。切换规则时基于筛选结果重新准备解析器。
    /// 返回的闭包只能看见记法数据与输入文本，不接收函数实现。
    pub fn register_declared_parser<T: 'static, P>(
        &mut self,
        id: &str,
        grammar: Grammar,
        prepare: impl Fn(ParserTable<'_>) -> Result<P, String> + 'static,
    ) -> Result<(), String>
    where
        P: Fn(&str) -> Result<T, String> + 'static,
    {
        let parser = Parser {
            output: TypeId::of::<T>(),
            grammar,
            input: Input::Declared(Box::new(move |spellings| {
                let parse = prepare(spellings)?;
                Ok(Rc::new(move |text, _| Ok(Box::new(parse(text)?))))
            })),
        };
        register(&mut self.parsers, "解析器", id, parser)
    }

    pub fn register_evaluator<T: 'static>(
        &mut self,
        id: &str,
        evaluate: impl Fn(&C, T) -> Result<O, String> + 'static,
    ) -> Result<(), String> {
        self.register_function_evaluator(id, move |context, parsed, _| evaluate(context, parsed))
    }

    /// 按当前生效的函数 ID 求值。可以在这里校验外部模块返回的指令与参数个数。
    pub fn register_function_evaluator<T: 'static>(
        &mut self,
        id: &str,
        evaluate: impl Fn(&C, T, &BTreeMap<String, Implementation<F>>) -> Result<O, String> + 'static,
    ) -> Result<(), String> {
        let evaluator = Evaluator {
            input: TypeId::of::<T>(),
            evaluate: Box::new(move |context, parsed, functions| {
                let value = parsed.downcast::<T>().map_err(|_| "模块绑定类型不一致")?;
                evaluate(context, *value, functions)
            }),
        };
        register(&mut self.evaluators, "求值器", id, evaluator)
    }

    pub fn register_pack(&mut self, id: &str, functions: Vec<Function<F>>) -> Result<(), String> {
        register(&mut self.packs, "函数包", id, functions)
    }

    /// 先校验方案声明的全部管线，再应用初始规则。
    pub fn bind(
        &self,
        plan: &Plan,
        defaults: &Defaults,
        rules: &Ruleset,
        context: C,
    ) -> Result<Pipelines<'_, C, O, F>, String> {
        if plan.id.trim().is_empty() || plan.modes.is_empty() {
            return Err("表达式方案需要标识和至少一种模式".into());
        }
        let mut modes = BTreeMap::new();
        for mode in &plan.modes {
            let path = format!("表达式方案「{}」模式「{}」", plan.id, mode.id);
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
                .bind_mode(mode, defaults)
                .map_err(|err| format!("{path}，{err}"))?;
            modes.insert(mode.id.clone(), binding);
        }
        Pipelines::new(modes, rules, context)
    }

    fn bind_mode(&self, mode: &Mode, defaults: &Defaults) -> Result<Binding<'_, C, O, F>, String> {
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
        let declared = matches!(parser.input, Input::Declared(_));
        let vocabulary =
            Vocabulary::bind(&parser.grammar, &packs, &mode.required_functions, declared)
                .map_err(|err| format!("解析器「{parser_id}」，{err}"))?;
        let full = vocabulary.filter(&ModeRules::new(&mode.id))?;
        let parse = parser
            .input
            .prepare(full.parser_table())
            .map_err(|err| format!("解析器「{parser_id}」，{err}"))?;
        Ok(Binding {
            title: mode.title.clone(),
            input: &parser.input,
            full: Rc::new(Active { table: full, parse }),
            evaluate: evaluator.evaluate.as_ref(),
            vocabulary,
        })
    }
}

pub(crate) struct Binding<'a, C, O, F> {
    pub title: String,
    input: &'a Input<F>,
    full: Rc<Active<F>>,
    pub evaluate: &'a Evaluate<C, O, F>,
    vocabulary: Vocabulary<F>,
}

pub(crate) struct Active<F> {
    pub table: Effective<F>,
    pub parse: Rc<Parse<F>>,
}

impl<C, O, F: Clone> Binding<'_, C, O, F> {
    pub fn prepare(&self, rule: &ModeRules) -> Result<Rc<Active<F>>, String> {
        if rule.disabled_functions.is_empty()
            && rule.disabled_symbols.is_empty()
            && rule.disabled_forms.is_empty()
        {
            return Ok(Rc::clone(&self.full));
        }
        let table = self.vocabulary.filter(rule)?;
        let parse = self.input.prepare(table.parser_table())?;
        Ok(Rc::new(Active { table, parse }))
    }
}
