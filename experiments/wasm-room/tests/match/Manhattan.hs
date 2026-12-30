{-# LANGUAGE ForeignFunctionInterface #-}
{-# LANGUAGE OverloadedStrings #-}
module Manhattan where

import Buffer (runUtf8)
import Coordinates (vector)
import qualified Data.Text as T
import Envelope (Entry, describe)

foreign export ccall "gwu_describe_v1" info :: Entry
foreign export ccall "gwu_apply_v1" run :: Entry

-- 以相同契约替换 C 版计分。调用者仍只传最终位置。
info :: Entry
info = describe "vec2i/v1" "points/v1" "" null

run :: Entry
run = runUtf8 16384 $ \split input -> case vector input of
  Just (x,y) | split == 0 -> Right ("{\"payload\":" <> T.pack (show (abs x + abs y)) <> "}")
  _ -> Left "expected final position"
