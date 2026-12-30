{-# LANGUAGE ForeignFunctionInterface #-}
module Send where

import Data.List (intercalate)
import Envelope

foreign export ccall "gwu_describe_v1" info :: Entry
foreign export ccall "gwu_apply_v1" run :: Entry

info :: Entry
info = describe "gwu.send/v1" "gwu.delivery/v1" "" null

-- 交接只通知新房主，宿主会在预览时核对目标、提交时另查队列空间。
-- 其余动作通知所有已加入的旁观者。
run :: Entry
run = apply $ \_ args -> do
  actor <- field "actor" args
  action <- field "action" args
  result <- field "result" args
  members <- field "members" args >>= strings
  let note who = "{\"to\":" ++ who ++ ",\"payload\":" ++ result ++ "}"
      transfer = action == "\"handoff\""
      recipients = if transfer then [result] else filter (/= actor) members
      notices = intercalate "," (map note recipients)
      required = if transfer then ",\"require_enqueue\":[" ++ result ++ "]" else ""
  Right ("{\"reply\":" ++ result ++ ",\"notices\":[" ++ notices ++ "]" ++ required ++ "}")
