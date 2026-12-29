{-# LANGUAGE ForeignFunctionInterface #-}
module Export where

import qualified Data.ByteString as BS
import qualified Data.Text as T
import qualified Data.Text.Encoding as UTF8
import Foreign (Ptr, Word8, castPtr, copyBytes)
import Power (Order (..), parsePower, prefix)

foreign export ccall "gwu_parse_pow_prefix_v1" parseGuest
  :: Ptr Word8 -> Int -> Int -> Int -> IO Int

-- 先复制输入，再用原缓冲区写回结果。正长度表示前缀序列，负长度表示诊断。
parseGuest :: Ptr Word8 -> Int -> Int -> Int -> IO Int
parseGuest ptr size capacity mode
  | size < 0 || size > capacity || size > 256 = pure 0
  | otherwise = do
      bytes <- BS.packCStringLen (castPtr ptr, size)
      let reply = do
            order <- case mode of
              0 -> Right LeftAssoc
              1 -> Right RightAssoc
              _ -> Left "invalid associativity"
            text <- either (const (Left "invalid UTF-8")) Right (UTF8.decodeUtf8' bytes)
            either (Left . show) (Right . prefix) (parsePower order (T.unpack text))
      either (writeReply negate) (writeReply id) reply
  where
    writeReply sign result =
      BS.useAsCStringLen (UTF8.encodeUtf8 (T.pack result)) $ \(source, len) ->
        if len > capacity then pure 0 else do
          copyBytes ptr (castPtr source) len
          pure (sign len)
