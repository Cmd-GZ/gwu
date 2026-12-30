{-# LANGUAGE ForeignFunctionInterface #-}
{-# LANGUAGE OverloadedStrings #-}
module LimitMotion where

import Buffer (runUtf8)
import Coordinates (point, pointMeta)
import qualified Data.Text as T
import Envelope (Entry, object)
import Motion (motion)

foreign export ccall "gwu_describe_v1" info :: Entry
foreign export ccall "gwu_apply_v1" run :: Entry

info :: Entry
info = runUtf8 16384 $ \option state ->
  case object (T.unpack state) >>= motion of
    Right _ | option == 0 ->
      Right $ "{\"abi\":\"room-json/v1\",\"kind\":\"step\",\"state\":\"motion/v1\",\
               \\"input\":\"point/v1\",\"output\":\"point/v1\",\"preview\":true,\
               \\"meta\":" <> pointMeta <> "}"
    _ -> Left "invalid motion/v1 initial state"

-- motion/v1 仅含 ASCII。先按当前规则检查位移，再让后续步骤处理坐标。
run :: Entry
run = runUtf8 16384 $ \offset bytes -> do
  let (state, input) = T.splitAt offset bytes
  (limit, axes) <- object (T.unpack state) >>= motion
  (dx, dy) <- maybe (Left "expected point/v1") Right (point input)
  let allowed axis delta = delta == 0 || (axis `elem` axes && abs delta <= limit)
  if allowed 'x' dx && allowed 'y' dy
    then Right ("{\"payload\":" <> input <> "}")
    else Left "motion outside current limits"
