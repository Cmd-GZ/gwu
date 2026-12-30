{-# LANGUAGE ForeignFunctionInterface #-}
{-# LANGUAGE OverloadedStrings #-}
module Point where

import Buffer (runUtf8)
import Coordinates (point, pointMeta)
import qualified Data.Text as T
import Foreign (Ptr, Word8)

foreign export ccall "gwu_describe_v1" describe :: Ptr Word8 -> Int -> Int -> Int -> IO Int
foreign export ccall "gwu_apply_v1" apply :: Ptr Word8 -> Int -> Int -> Int -> IO Int

describe :: Ptr Word8 -> Int -> Int -> Int -> IO Int
describe = runUtf8 16384 $ \option bytes ->
  if option == 0 && T.null bytes
    then Right $ "{\"abi\":\"room-json/v1\",\"kind\":\"step\",\"input\":\"point/v1\",\
                 \\"output\":\"vec2i/v1\",\"preview\":true,\"meta\":" <> pointMeta <> "}"
    else Left "unexpected state during binding"

apply :: Ptr Word8 -> Int -> Int -> Int -> IO Int
apply = runUtf8 16384 $ \split input ->
  if split /= 0 then Left "unexpected state during execution"
  else case point input of
    Nothing -> Left "expected point/v1"
    Just (x, y) -> Right ("{\"payload\":" <> T.pack (show [x, y]) <> "}")
