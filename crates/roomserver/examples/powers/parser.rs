#[derive(Clone, Copy)]
pub enum Associativity {
    Left,
    Right,
}

// 语法只决定何时组合两个子表达式，具体表示由调用方选择。
pub trait Build: Sized {
    fn number(value: u32) -> Self;
    fn pow(base: Self, exponent: Self) -> Self;
}

pub fn parse<T: Build>(source: &str, order: Associativity) -> Result<T, String> {
    // 连续右结合与嵌套括号都会递归，给这个实验设一个小上限。
    if source.len() > 256 {
        return Err("表达式超过 256 字节".into());
    }
    let mut parser = Cursor {
        source,
        rest: source.trim_start(),
        order,
    };
    let expression = parser.power()?;
    if !parser.rest.is_empty() {
        return Err(parser.error("预期为 ^ 或表达式结束"));
    }
    Ok(expression)
}

struct Cursor<'a> {
    source: &'a str,
    // 与 source 共享文本，始终从下一个非空白字符开始。
    rest: &'a str,
    order: Associativity,
}

impl Cursor<'_> {
    fn power<T: Build>(&mut self) -> Result<T, String> {
        let mut base = self.atom()?;
        while self.eat('^') {
            let exponent = match self.order {
                // 2^3^2 先组合 2^3，再由本层循环处理 ^2。
                Associativity::Left => self.atom()?,
                // 让右侧递归先组合 3^2，作为 2 的指数。
                Associativity::Right => self.power()?,
            };
            base = T::pow(base, exponent);
        }
        Ok(base)
    }

    fn atom<T: Build>(&mut self) -> Result<T, String> {
        if self.eat('(') {
            let inner = self.power()?;
            if !self.eat(')') {
                return Err(self.error("缺少右括号 )"));
            }
            return Ok(inner);
        }

        let digits = self.rest.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            return Err(self.error("预期为非负整数或左括号 ("));
        }
        let (literal, rest) = self.rest.split_at(digits);
        let value = literal
            .parse()
            .map_err(|_| self.error("整数超出 u32 范围"))?;
        self.rest = rest.trim_start();
        Ok(T::number(value))
    }

    fn eat(&mut self, symbol: char) -> bool {
        if let Some(rest) = self.rest.strip_prefix(symbol) {
            self.rest = rest.trim_start();
            true
        } else {
            false
        }
    }

    fn error(&self, message: &str) -> String {
        let consumed = self.source.len() - self.rest.len();
        let position = self.source[..consumed].chars().count() + 1;
        format!("第 {position} 个字符处{message}")
    }
}
