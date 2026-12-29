//! samples/v1 仅约定离散求值。取样策略、断点和越界裁剪留给轨迹模块。
use crate::{Modules, Point, pipeline};
use gwu_wasm_host::Guest;

pub const MAX_POINTS: usize = 513;
const CAPACITY: usize = 64 * 1024;
const RECORD: usize = 9;
// 每批最多执行这么多次后缀指令，另受宿主燃料限制。
// 最长程序有 512 条指令，因此单个点列至多拆成 17 批。
const MAX_OPERATIONS: usize = 16_384;

pub fn bind<C, V>(
    modules: &mut Modules<C, V>,
    id: &str,
    guest: Guest,
    run: impl Fn(&C, &Sampler<'_>) -> Result<V, String> + 'static,
) -> Result<(), String> {
    if guest.call("", 2).map_err(|e| e.to_string())? != "samples/v1" {
        return Err("求值模块不支持 samples/v1".into());
    }
    pipeline::evaluator(modules, id, move |context, program| {
        let sampler = Sampler {
            guest: &guest,
            program,
            batch_size: MAX_OPERATIONS / program.split(' ').count(),
        };
        run(context, &sampler)
    })
}

pub fn validate(points: &[Point]) -> Result<(), String> {
    if !(1..=MAX_POINTS).contains(&points.len()) {
        return Err(format!("每次需要 1 到 {MAX_POINTS} 个求值点"));
    }
    points.iter().try_for_each(Point::validate)
}

/// 借用当前表达式已绑定的程序。调用者只决定取哪些点，不持有 Wasm 实例。
pub struct Sampler<'a> {
    guest: &'a Guest,
    program: &'a str,
    batch_size: usize,
}

impl Sampler<'_> {
    /// 接受 1 至 513 个有限坐标。数学上的缺失值为 None，模块错误返回 Err。
    pub fn sample(&self, points: &[Point]) -> Result<Vec<Option<f64>>, String> {
        validate(points)?;
        let Self {
            guest,
            program,
            batch_size,
        } = *self;
        let mut values = Vec::with_capacity(points.len());
        let mut request = Vec::with_capacity(4 + batch_size.min(points.len()) * 16 + program.len());
        for chunk in points.chunks(batch_size) {
            request.clear();
            request.extend((chunk.len() as u32).to_le_bytes());
            for point in chunk {
                request.extend(point.x.to_le_bytes());
                request.extend(point.y.to_le_bytes());
            }
            request.extend_from_slice(program.as_bytes());
            let reply = guest
                .call_bytes(&request, 2, CAPACITY)
                .map_err(|e| format!("从第 {} 点开始的求值批次失败，{e}", values.len() + 1))?;
            decode(&reply, chunk.len(), &mut values)?;
        }
        Ok(values)
    }
}

fn decode(reply: &[u8], count: usize, values: &mut Vec<Option<f64>>) -> Result<(), String> {
    let (records, rest) = reply.as_chunks::<RECORD>();
    if records.len() != count || !rest.is_empty() {
        return Err("求值模块返回的点数或记录长度不符".into());
    }
    for record in records {
        let value = f64::from_le_bytes(record[1..].try_into().unwrap());
        values.push(match record[0] {
            0 if value.is_finite() => Some(value),
            1 if value.to_bits() == 0 => None,
            _ => return Err(format!("第 {} 个求值点的回复无效", values.len() + 1)),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_broken_reply_is_not_a_gap_in_the_curve() {
        for (status, x) in [
            (0, f64::INFINITY),
            (0, f64::NAN),
            (1, -0.0),
            (1, 3.0),
            (2, 0.0),
        ] {
            let mut reply = vec![0; RECORD];
            reply.push(status);
            reply.extend(x.to_le_bytes());
            assert!(
                decode(&reply, 2, &mut Vec::new())
                    .unwrap_err()
                    .contains("第 2 个")
            );
        }
        assert!(decode(&[0; RECORD], 2, &mut Vec::new()).is_err());
        assert!(decode(&[0; RECORD + 1], 1, &mut Vec::new()).is_err());
    }
}
