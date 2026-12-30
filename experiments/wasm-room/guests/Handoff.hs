{-# LANGUAGE ForeignFunctionInterface #-}
{-# LANGUAGE OverloadedStrings #-}
module Handoff where

import Buffer (runBytes)
import qualified Data.ByteString.Char8 as B
import qualified Data.Text.Encoding as UTF8
import Envelope (Entry, describe, isString)

foreign export ccall "gwu_describe_v1" info :: Entry
foreign export ccall "gwu_apply_v1" run :: Entry

info :: Entry
info = describe "owner/v1" "owner/v1" "owner/v1" isString

-- 只提出新值。旧房主的权限和目标能否接收通知分别由另两份绑定检查。
run :: Entry
run = runBytes 16384 $ \offset text ->
  let target = B.drop offset (UTF8.encodeUtf8 text)
  in if isString (B.unpack target)
     then Right ("{\"next\":" <> target <> ",\"payload\":" <> target <> "}")
     else Left "expected player identity"
