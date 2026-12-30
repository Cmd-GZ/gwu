//! 根据真实调用缓冲区中的字节，在两种定长测试回复之间选择。
pub fn guest_if(info: &str, entry: &str, condition: &str, one: &str, two: &str) -> Vec<u8> {
    wat::parse_str(format!(
        r#"(module
            (memory (export "memory") 2)
            (func (export "_initialize"))
            (func (export "malloc") (param i32) (result i32) (i32.const 1024))
            (data (i32.const 0) {info:?})
            (data (i32.const 512) {one:?})
            (data (i32.const 768) {two:?})
            (func $copy (param i32 i32 i32) (result i32)
                (memory.copy (local.get 0) (local.get 1) (local.get 2)) (local.get 2))
            (func (export "gwu_describe_v1") (param i32 i32 i32 i32) (result i32)
                (call $copy (local.get 0) (i32.const 0) (i32.const {})))
            (func (export "{entry}") (param i32 i32 i32 i32) (result i32)
                (if (result i32)
                    {condition}
                    (then (call $copy (local.get 0) (i32.const 512) (i32.const {})))
                    (else (call $copy (local.get 0) (i32.const 768) (i32.const {}))))))"#,
        info.len(),
        one.len(),
        two.len()
    ))
    .unwrap()
}
