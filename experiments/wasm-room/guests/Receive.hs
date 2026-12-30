{-# LANGUAGE ForeignFunctionInterface #-}
module Receive where

import Data.List (dropWhileEnd)
import Envelope

foreign export ccall "gwu_describe_v1" info :: Entry
foreign export ccall "gwu_apply_v1" run :: Entry

info :: Entry
info = describe "gwu.receive/v1" "gwu.input/v1" "" null

-- 本例允许命令两端有 ASCII 空格，其他动作原样交给自己的处理步骤。
run :: Entry
run = apply $ \_ args -> do
  action <- field "action" args
  payload <- field "payload" args
  if action /= "\"run\"" then Right payload
  else if isString payload
    then let trim = dropWhileEnd (== ' ') . dropWhile (== ' ')
             body = take (length payload - 2) (drop 1 payload)
         in Right ("\"" ++ trim body ++ "\"")
    else Left "command must be a string"
