{-# LANGUAGE ForeignFunctionInterface #-}
module Authorize where

import Envelope

foreign export ccall "gwu_describe_v1" info :: Entry
foreign export ccall "gwu_apply_v1" run :: Entry

info :: Entry
info = describe "gwu.authorize/v1" "gwu.decision/v1" "owner/v1" isString

-- 授权只认原房主。候选值用于检查转让目标，不能给自己取得权限。
run :: Entry
run = apply $ \owner args -> do
  actor <- field "actor" args
  action <- field "action" args
  candidate <- field "candidate" args
  result <- field "result" args
  let allow = Right "{\"allow\":true}"
      deny = Right "{\"allow\":false}"
  case action of
    "\"handoff\"" | actor == owner && candidate == result && isString candidate -> allow
    _ | candidate /= owner -> deny
    "\"configure\"" | actor == owner ->
      Right ("{\"allow\":true,\"parameters\":{\"format\":\"motion/v1\",\"value\":" ++ result ++ "}}")
    "\"run\"" | actor == owner -> Right "{\"allow\":true,\"actions\":[\"set\",\"move\"]}"
    "\"set\"" -> allow
    "\"move\"" -> allow
    _ -> deny
