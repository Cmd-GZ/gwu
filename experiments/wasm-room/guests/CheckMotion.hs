{-# LANGUAGE ForeignFunctionInterface #-}
module CheckMotion where

import Envelope
import Motion (motion)

foreign export ccall "gwu_describe_v1" info :: Entry
foreign export ccall "gwu_apply_v1" run :: Entry

-- 初值也要经过 run。这里仅检查宿主提供了状态段。
info :: Entry
info = describe "motion/v1" "gwu.validation/v1" "motion/v1" (not . null)

run :: Entry
run = apply $ \_ args -> Right $ case motion args of
  Right (limit, _) | limit >= 1 && limit <= 100 -> "true"
  _ -> "false"
