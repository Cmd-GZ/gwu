{-# LANGUAGE ForeignFunctionInterface #-}
{-# LANGUAGE OverloadedStrings #-}
module Swap where

import Buffer (runUtf8)
import Control.Monad (guard)
import qualified Data.Text as T
import Data.Text.Read (decimal)
import Foreign (Ptr, Word8)

foreign export ccall "gwu_describe_v1" describe :: Ptr Word8 -> Int -> Int -> Int -> IO Int
foreign export ccall "gwu_apply_v1" apply :: Ptr Word8 -> Int -> Int -> Int -> IO Int

describe :: Ptr Word8 -> Int -> Int -> Int -> IO Int
describe = runUtf8 65536 $ \option text ->
  if option == 0 && vector text /= Nothing
    then Right "{\"abi\":\"room-json/v1\",\"kind\":\"step\",\"state\":\"vec2i/v1\",\
               \\"input\":\"command/v1\",\"output\":\"vec2i/v1\",\"preview\":true,\
               \\"meta\":{\"commands\":[\"/swap\"]}}"
    else Left "invalid vec2i/v1 initial state"

coordinate :: T.Text -> Maybe Int
coordinate text = do
  let (sign, digits) = case T.stripPrefix "-" text of
        Just rest -> (negate, rest)
        Nothing -> (id, text)
  guard (T.length digits <= 7 && (digits == "0" || not (T.isPrefixOf "0" digits)))
  Right (value, "") <- pure (decimal digits)
  guard (value <= 1000000)
  pure (sign value)

vector :: T.Text -> Maybe (Int, Int)
vector text = do
  pair <- T.stripPrefix "[" text >>= T.stripSuffix "]"
  [a, b] <- pure (T.splitOn "," pair)
  (,) <$> coordinate a <*> coordinate b

-- 合法状态只含 ASCII。命令步只输出转换后的载荷，状态写入由后续步骤负责。
apply :: Ptr Word8 -> Int -> Int -> Int -> IO Int
apply = runUtf8 65536 $ \split text -> do
  let (state, input) = T.splitAt split text
  (x, y) <- maybe (Left "invalid vec2i/v1 state") Right (vector state)
  if input == "\"/swap\""
    then Right ("{\"payload\":" <> T.pack (show [y, x]) <> "}")
    else Left "expected /swap"
