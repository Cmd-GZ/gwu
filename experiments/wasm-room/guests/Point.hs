{-# LANGUAGE ForeignFunctionInterface #-}
{-# LANGUAGE OverloadedStrings #-}
module Point where

import Buffer (runUtf8)
import Control.Applicative ((<|>))
import Coordinates (coordinate)
import qualified Data.Text as T
import Foreign (Ptr, Word8)

foreign export ccall "gwu_describe_v1" describe :: Ptr Word8 -> Int -> Int -> Int -> IO Int
foreign export ccall "gwu_apply_v1" apply :: Ptr Word8 -> Int -> Int -> Int -> IO Int

describe :: Ptr Word8 -> Int -> Int -> Int -> IO Int
describe = runUtf8 16384 $ \option bytes ->
  if option == 0 && T.null bytes
    then Right "{\"abi\":\"room-json/v1\",\"kind\":\"step\",\"input\":\"point/v1\",\
               \\"output\":\"vec2i/v1\",\"preview\":true,\"meta\":{\"fields\":[\
               \{\"id\":\"x\",\"type\":\"integer\",\"default\":0},\
               \{\"id\":\"y\",\"type\":\"integer\",\"default\":0}]}}"
    else Left "unexpected state during binding"

-- 宿主已解码并重新编码为紧凑 JSON。这里只接受两个整数字段，顺序不限。
point :: T.Text -> Maybe [Int]
point text = do
  object <- T.stripPrefix "{" text >>= T.stripSuffix "}"
  [a, b] <- pure (T.splitOn "," object)
  let xy first second = do
        x <- T.stripPrefix "\"x\":" first >>= coordinate
        y <- T.stripPrefix "\"y\":" second >>= coordinate
        pure [x, y]
  xy a b <|> xy b a

apply :: Ptr Word8 -> Int -> Int -> Int -> IO Int
apply = runUtf8 16384 $ \split input ->
  if split /= 0 then Left "unexpected state during execution"
  else case point input of
    Nothing -> Left "expected point/v1"
    Just pair -> Right ("{\"payload\":" <> T.pack (show pair) <> "}")
