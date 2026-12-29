module Buffer (runUtf8, runBytes) where

import qualified Data.ByteString as BS
import qualified Data.Text as T
import qualified Data.Text.Encoding as UTF8
import Foreign (Ptr, Word8, castPtr, copyBytes)

-- 先复制输入，再用原缓冲区写回结果。长度按字节计，负号表示诊断。
runUtf8 :: Int -> (Int -> T.Text -> Either String T.Text)
        -> Ptr Word8 -> Int -> Int -> Int -> IO Int
runUtf8 limit run = runBytes limit (\mode text -> UTF8.encodeUtf8 <$> run mode text)

-- 输入与错误消息仍然是 UTF-8，成功的结果也可以携带二进制记录。
runBytes :: Int -> (Int -> T.Text -> Either String BS.ByteString)
         -> Ptr Word8 -> Int -> Int -> Int -> IO Int
runBytes limit run ptr size capacity option
  | size < 0 || size > capacity || size > limit = pure 0
  | otherwise = do
      bytes <- BS.packCStringLen (castPtr ptr, size)
      let reply = do
            text <- either (const (Left "invalid UTF-8")) Right (UTF8.decodeUtf8' bytes)
            run option text
      either (writeReply negate . UTF8.encodeUtf8 . T.pack) (writeReply id) reply
  where
    writeReply sign result =
      BS.useAsCStringLen result $ \(source, len) ->
        if len > capacity then pure 0 else do
          copyBytes ptr (castPtr source) len
          pure (sign len)
