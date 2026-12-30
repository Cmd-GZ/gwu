//! 进程内按代码内容复用编译结果。每次调用都有新的线性内存和燃料。
use std::{collections::BTreeMap, rc::Rc};
use wasmi::{
    Caller, CompilationMode, Config, Engine, Error, ExternType, Linker, Module, Store, StoreLimits,
    StoreLimitsBuilder, ValType, ValType::I32,
};

pub mod artifact;

#[cfg(test)]
mod tests;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
pub const MAX_MODULE: usize = 8 * 1024 * 1024;
const CAPACITY: usize = 2048;
const MAX_BUFFER: usize = 64 * 1024;
const WASI: &str = "wasi_snapshot_preview1";

pub struct Cache {
    config: Config,
    entries: BTreeMap<Vec<u8>, Rc<Code>>,
}

struct Code {
    module: Module,
    linker: Linker<StoreLimits>,
}

#[derive(Clone)]
pub struct Guest {
    code: Rc<Code>,
    entry: Rc<str>,
}

impl Default for Cache {
    fn default() -> Self {
        Self::new()
    }
}

impl Cache {
    pub fn new() -> Self {
        let mut config = Config::default();
        config
            .compilation_mode(CompilationMode::Eager)
            .consume_fuel(true)
            .allow_start_fn(false)
            .wasm_multi_memory(false);
        Self {
            config,
            entries: BTreeMap::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// 只统计缓存用于判等的 Wasm 原始字节。引擎内部表示和实例内存不计入。
    pub fn source_bytes(&self) -> usize {
        self.entries.keys().map(Vec::len).sum()
    }

    /// 只回收既没有活动绑定也没有存活房间引用的代码，返回移除的条目数。
    /// 由嵌入方选择回收时机，未回收时即使没有打开的房间也能命中缓存。
    pub fn discard_unused(&mut self) -> usize {
        let before = self.len();
        self.entries.retain(|_, code| Rc::strong_count(code) > 1);
        before - self.len()
    }

    pub fn bind(&mut self, bytes: &[u8], entry: &str) -> Result<Guest> {
        if bytes.len() > MAX_MODULE {
            return Err("单个模块超过 8 MiB".into());
        }
        // 样本很少，直接用完整字节判等。模块名、路径、房间号都不决定代码身份。
        let cached = self.entries.get(bytes);
        let code = if let Some(code) = cached {
            Rc::clone(code)
        } else {
            // wasmi 在 Engine 中存放已编译指令。不同字节使用各自的引擎，
            // 使旧版本能独立释放，相同字节的多个入口仍共用一个 Code。
            let module = Module::new(&Engine::new(&self.config), bytes)?;
            let linker = restricted_linker(&module)?;
            Rc::new(Code { module, linker })
        };
        // 即使复用代码，也要逐次检查入口和签名。角色与格式由调用方校验。
        let export = code.module.get_export(entry);
        let func = export.as_ref().and_then(|item| item.func());
        if !func.is_some_and(|f| f.params() == [I32; 4] && f.results() == [I32]) {
            return Err(function_error(&code.module, entry, "(i32, i32, i32, i32) -> i32").into());
        }
        let guest = Guest {
            code,
            entry: entry.into(),
        };
        if cached.is_none() {
            // 在开房前验证导入项、内存限制、初始化和分配接口。
            guest.instantiate()?;
            self.entries
                .insert(bytes.to_owned(), Rc::clone(&guest.code));
        }
        Ok(guest)
    }
}

// 仅在函数校验失败时展开实际签名，便于组件作者核对导出。
fn function_error(module: &Module, name: &str, expected: &str) -> String {
    let problem = match module.get_export(name) {
        None => format!("模块缺少入口 {name}"),
        Some(ExternType::Func(f)) => {
            let types = |values: &[ValType]| {
                values
                    .iter()
                    .map(|v| format!("{v:?}"))
                    .collect::<Vec<_>>()
                    .join(", ")
                    .to_ascii_lowercase()
            };
            let params = types(f.params());
            let results = types(f.results());
            let result = if f.results().len() == 1 {
                results
            } else {
                format!("({results})")
            };
            format!("模块入口 {name} 签名不匹配，实际为 ({params}) -> {result}")
        }
        Some(ExternType::Memory(_)) => format!("导出 {name} 的类型为线性内存"),
        Some(ExternType::Table(_)) => format!("导出 {name} 的类型为表"),
        Some(ExternType::Global(_)) => format!("导出 {name} 的类型为全局变量"),
    };
    format!("{problem}，期望 {expected}")
}

type Session = Store<StoreLimits>;

impl Guest {
    fn instantiate(&self) -> Result<(Session, wasmi::Instance)> {
        let limits = StoreLimitsBuilder::new()
            .memory_size(32 * 1024 * 1024)
            .memories(1)
            .tables(1)
            .table_elements(65536)
            .trap_on_grow_failure(true)
            .build();
        let mut store = Store::new(self.code.module.engine(), limits);
        store.limiter(|limits| limits);
        store.set_fuel(20_000_000)?;
        let instance = self
            .code
            .linker
            .instantiate_and_start(&mut store, &self.code.module)?;
        instance.get_memory(&store, "memory").ok_or_else(|| {
            if self.code.module.get_export("memory").is_some() {
                "导出 memory 需要线性内存类型"
            } else {
                "缺少 memory"
            }
        })?;
        instance
            .get_typed_func::<i32, i32>(&store, "malloc")
            .map_err(|_| function_error(&self.code.module, "malloc", "(i32) -> i32"))?;
        instance
            .get_typed_func::<(), ()>(&store, "_initialize")
            .map_err(|_| function_error(&self.code.module, "_initialize", "() -> ()"))?
            .call(&mut store, ())
            .map_err(|err| format!("调用 _initialize 失败，{err}"))?;
        Ok((store, instance))
    }

    pub fn call(&self, input: &str, option: i32) -> Result<String> {
        self.call_with_capacity(input, option, CAPACITY)
    }

    /// 通过同一个字节接口交换 UTF-8 文本。
    pub fn call_with_capacity(&self, input: &str, option: i32, capacity: usize) -> Result<String> {
        let reply = self.call_bytes(input.as_bytes(), option, capacity)?;
        Ok(String::from_utf8(reply)?)
    }

    /// 输入和回复共用 1 到 65,536 字节的缓冲区。成功时保留原始字节，负长度表示 UTF-8 诊断。
    pub fn call_bytes(&self, input: &[u8], option: i32, capacity: usize) -> Result<Vec<u8>> {
        if !(1..=MAX_BUFFER).contains(&capacity) {
            return Err(format!("模块缓冲区容量须在 1 到 {MAX_BUFFER} 字节之间").into());
        }
        if input.len() > capacity {
            return Err("输入超过模块缓冲区".into());
        }
        let (mut store, instance) = self.instantiate()?;
        let memory = instance.get_memory(&store, "memory").ok_or("缺少 memory")?;
        let alloc = instance.get_typed_func::<i32, i32>(&store, "malloc")?;
        let run = instance.get_typed_func::<(i32, i32, i32, i32), i32>(&store, &self.entry)?;
        let ptr = alloc
            .call(&mut store, capacity as i32)
            .map_err(|err| format!("调用 malloc 失败，{err}"))?;
        if ptr <= 0 || (ptr as usize) > memory.data_size(&store).saturating_sub(capacity) {
            return Err("模块缓冲区地址无效".into());
        }
        memory.write(&mut store, ptr as usize, input)?;
        let args = (ptr, input.len() as i32, capacity as i32, option);
        let len = run.call(&mut store, args)?;
        let size = len.unsigned_abs() as usize;
        if !(1..=capacity).contains(&size) {
            return Err("模块返回的长度无效".into());
        }
        let mut reply = vec![0; size];
        memory.read(&store, ptr as usize, &mut reply)?;
        if len < 0 {
            return Err(String::from_utf8(reply)?.into());
        }
        Ok(reply)
    }
}

// 纯计算样本只需要空环境和固定时钟。标准库可能链接其他符号，
// 但一旦实际调用便中止。这里没有接入宿主的文件、网络或标准输入输出。
fn restricted_linker(module: &Module) -> Result<Linker<StoreLimits>> {
    let mut linker = Linker::new(module.engine());
    linker.func_wrap(
        WASI,
        "environ_sizes_get",
        |mut caller: Caller<'_, StoreLimits>, a: i32, b: i32| {
            write_zero(&mut caller, a, &[0; 4])?;
            write_zero(&mut caller, b, &[0; 4])
        },
    )?;
    linker.func_wrap(WASI, "environ_get", |_: i32, _: i32| 0_i32)?;
    linker.func_wrap(
        WASI,
        "clock_time_get",
        |mut caller: Caller<'_, StoreLimits>, _: i32, _: i64, ptr: i32| {
            write_zero(&mut caller, ptr, &[0; 8])
        },
    )?;
    for import in module.imports() {
        let name = import.name();
        if import.module() != WASI {
            return Err(format!("不支持导入 {}.{name}", import.module()).into());
        }
        match name {
            "environ_sizes_get" | "environ_get" | "clock_time_get" => continue,
            "proc_exit" | "poll_oneoff" => {}
            _ if name.starts_with("fd_") || name.starts_with("path_") => {}
            _ => return Err(format!("不支持导入 {WASI}.{name}").into()),
        }
        let ty = import.ty().func().ok_or("只允许导入函数")?;
        let message = format!("禁止调用 {WASI}.{name}");
        linker.func_new(WASI, name, ty.clone(), move |_, _, _| {
            Err(Error::new(message.clone()))
        })?;
    }
    Ok(linker)
}

fn write_zero(
    caller: &mut Caller<'_, StoreLimits>,
    ptr: i32,
    bytes: &[u8],
) -> std::result::Result<i32, Error> {
    let memory = caller
        .get_export("memory")
        .and_then(|e| e.into_memory())
        .ok_or_else(|| Error::new("缺少 memory"))?;
    memory
        .write(caller, ptr as usize, bytes)
        .map_err(|_| Error::new("WASI 写入越界"))?;
    Ok(0)
}
