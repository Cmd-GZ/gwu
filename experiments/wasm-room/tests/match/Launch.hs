{-# LANGUAGE ForeignFunctionInterface #-}
module Launch where

import Control.Monad (unless)
import Coordinates (point)
import qualified Data.Text as T
import Envelope (Entry, field)
import Round

foreign export ccall "gwu_describe_v1" info :: Entry
foreign export ccall "gwu_apply_v1" run :: Entry
foreign export ccall "gwu_resume_v1" resume :: Entry

info :: Entry
info = parent "step" "\"input\":\"round-point/v1\",\"preview\":true"
              "limit" "\"input\":\"point/v1\",\"output\":\"point/v1\""

run :: Entry
run = entry $ \r args -> do
  checkNumber r args
  unless (phase r == Ready && length args == 3) (Left "not ready for a move")
  x <- field "x" args
  y <- field "y" args
  Right $ "{\"call\":\"limit\",\"input\":{\"x\":" ++ x ++ ",\"y\":" ++ y ++ "},\"context\":null}"

resume :: Entry
resume = entry $ \r reply -> do
  raw <- field "payload" reply
  delta <- maybe (Left "invalid checked point") Right (point (T.pack raw))
  unless (phase r == Ready) (Left "round changed during validation")
  Right $ publish r {phase = Running, online = 2, velocity = delta, remaining = 3}
