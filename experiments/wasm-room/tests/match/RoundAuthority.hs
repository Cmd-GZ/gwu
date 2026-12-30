{-# LANGUAGE ForeignFunctionInterface #-}
module RoundAuthority where

import Envelope
import Round

foreign export ccall "gwu_describe_v1" info :: Entry
foreign export ccall "gwu_apply_v1" run :: Entry

info :: Entry
info = describe "gwu.authorize/v1" "gwu.decision/v1" "round/v1" initial

-- 只读操作前的房主和阶段。调参仅在第一局开始前开放。
run :: Entry
run = apply $ \state args -> do
  r <- parseRound state
  actor <- field "actor" args
  action <- field "action" args
  result <- field "result" args
  let host = actor == owner r
      allow = Right "{\"allow\":true}"
  case action of
    "\"configure\"" | host && phase r == Waiting ->
      Right ("{\"allow\":true,\"parameters\":{\"format\":\"motion/v1\",\"value\":" ++ result ++ "}}")
    "\"start\"" | host && phase r `elem` [Waiting, Settled] -> allow
    "\"move\"" | phase r == Ready -> allow
    _ -> Right "{\"allow\":false}"
