{-# LANGUAGE ForeignFunctionInterface #-}
module PairDelivery where

import Control.Monad (unless)
import Data.List (intercalate)
import Envelope

foreign export ccall "gwu_describe_v1" info :: Entry
foreign export ccall "gwu_apply_v1" run :: Entry

info :: Entry
info = describe "gwu.send/v1" "gwu.delivery/v1" "" null

-- 开局和移动要求双端都能排入本次结果，等待时允许房主单独调整参数。
run :: Entry
run = apply $ \_ args -> do
  actor <- field "actor" args
  action <- field "action" args
  result <- field "result" args
  raw <- field "members" args
  members <- strings raw
  let both = action `elem` ["\"start\"", "\"move\""]
  unless (not both || length members == 2) (Left "expected two joined players")
  let note who = "{\"to\":" ++ who ++ ",\"payload\":" ++ result ++ "}"
      notices = intercalate "," (map note (filter (/= actor) members))
      required = if both then ",\"require_enqueue\":" ++ raw else ""
  Right ("{\"reply\":" ++ result ++ ",\"notices\":[" ++ notices ++ "]" ++ required ++ "}")
