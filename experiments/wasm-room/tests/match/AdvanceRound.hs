{-# LANGUAGE ForeignFunctionInterface #-}
module AdvanceRound where

import Control.Monad (unless)
import Envelope (Entry, field)
import Round

foreign export ccall "gwu_describe_v1" info :: Entry
foreign export ccall "gwu_tick_v1" run :: Entry
foreign export ccall "gwu_resume_v1" resume :: Entry

info :: Entry
info = parent "task" "\"input\":\"gwu.tick-count/v1\""
              "score" "\"input\":\"vec2i/v1\",\"output\":\"points/v1\""

advance :: Round -> Round
advance r = r {position = (x+dx, y+dy), remaining = remaining r - 1}
  where (x,y) = position r
        (dx,dy) = velocity r

-- 成员变化只在拍边界取样。暂停和恢复的那一拍都不消耗位移。
run :: Entry
run = entry $ \r args -> do
  n <- field "joined" args >>= natural
  let changed p = Right $ publish r {phase = p, online = n}
  case phase r of
    Running | n /= 2 -> changed Paused
    Paused | n == 2 -> changed Running
    Running | remaining r > 1 -> Right (publish (advance r))
    Running | remaining r == 1 -> Right $
      "{\"call\":\"score\",\"input\":" ++ vec (position (advance r))
      ++ ",\"context\":" ++ encode r ++ "}"
    Running -> Left "no remaining steps"
    Settled -> Right "{}"
    _ | n /= online r -> changed (phase r)
      | otherwise -> Right "{}"

resume :: Entry
resume = entry $ \r reply -> do
  before <- field "context" reply >>= parseRound
  points <- field "payload" reply >>= natural
  unless (r == before && phase r == Running && remaining r == 1)
    (Left "round changed during settlement")
  Right $ publish (advance r) {phase = Settled, score = Just points}
