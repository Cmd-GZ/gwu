//! samples/v1 仅约定离散求值。取样策略、断点和越界裁剪留给轨迹模块。
use crate::{Modules, Point, pipeline};
use gwu_wasm_host::Guest;

pub const MAX_POINTS: usize = 513;
const CAPACITY: usize = 64 * 1024;
const RECORD: usize = 9;
// 每批最多执行这么多次后缀指令，另受宿主燃料限制。
// 最长程序有 512 条指令，因此每次提交至多拆成 17 批。
const MAX_OPERATIONS: usize = 16_384;

pub fn bind(
    modules: &mut Modules<Vec<Point>, Vec<Option<f64>>>,
    id: &str,
    guest: Guest,
) -> Result<(), String> {
    if guest.call("", 2).map_err(|e| e.to_string())? != "samples/v1" {
        return Err("求值模块不支持 samples/v1".into());
    }
    pipeline::evaluator(modules, id, move |points, program| {
        // 只解析和绑定一次。根据程序长度预先分批，某批失败时整次提交失败。
        let batch_size = MAX_OPERATIONS / program.split(' ').count();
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
    })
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
