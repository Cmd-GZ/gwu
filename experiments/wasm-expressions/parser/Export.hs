{-# LANGUAGE ForeignFunctionInterface #-}
module Export where

import Buffer (runUtf8)
import qualified Data.Text as Text
import Expression (parse, postfix)
import Foreign (Ptr, Word8)
import Grammar (decode)

foreign export ccall "gwu_parse_postfix_v1" parseGuest
  :: Ptr Word8 -> Int -> Int -> Int -> IO Int

parseGuest :: Ptr Word8 -> Int -> Int -> Int -> IO Int
parseGuest = runUtf8 65536 $ \option input -> do
  (grammar, source) <- decode input
  case option of
    0 | null source -> Right (Text.pack "grammar/v1")
    1 -> postfix <$> parse grammar source
    _ -> Left "无效解析请求"
