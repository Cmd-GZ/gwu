{-# LANGUAGE ForeignFunctionInterface #-}
module Start where

import Control.Monad (unless)
import Envelope (Entry, describe)
import Round

foreign export ccall "gwu_describe_v1" info :: Entry
foreign export ccall "gwu_apply_v1" run :: Entry

info :: Entry
info = describe "previous-round/v1" "round/v1" "round/v1" initial

-- 请求带着玩家最后看见的局号。重发的开局请求不能再开一局。
run :: Entry
run = entry $ \r args -> do
  checkNumber r args
  unless (length args == 1 && phase r `elem` [Waiting, Settled] && number r < 1000000)
    (Left "cannot start now")
  Right $ publish (Round (owner r) (number r + 1) Ready 2 (0,0) (0,0) 0 Nothing)
