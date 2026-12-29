{-# LANGUAGE ForeignFunctionInterface, OverloadedStrings #-}
module Export where

import Buffer (runBytes)
import qualified Data.ByteString as BS
import qualified Data.ByteString.Builder as Builder
import qualified Data.ByteString.Lazy as Lazy
import qualified Data.Text.Encoding as UTF8
import Expression (Expr (..), Site (..), parse, postfix)
import Foreign (Ptr, Word8)
import Grammar (Form (..), decode, form)

foreign export ccall "gwu_parse_postfix_v1" parseGuest
  :: Ptr Word8 -> Int -> Int -> Int -> IO Int

parseGuest :: Ptr Word8 -> Int -> Int -> Int -> IO Int
parseGuest = runBytes 65536 $ \option input -> do
  (grammar, source) <- decode input
  case option of
    0 | null source -> Right "grammar/v1"
    1 -> UTF8.encodeUtf8 . postfix <$> parse grammar source
    2 | null source -> Right "sites/v1"
    3 -> withSites <$> parse grammar source
    _ -> Left "无效解析请求"

-- 每条应用指令附带一条定长记录。字面量没有记法，不占记录。
withSites :: Expr -> BS.ByteString
withSites tree = UTF8.encodeUtf8 (postfix tree) <> "\n" <> records
  where
    records = Lazy.toStrict (Builder.toLazyByteString (emit tree))
    emit (Number _) = mempty
    emit (Apply e (Site start end scope) args) =
      foldMap emit args <> Builder.word8 (tag (form e))
      <> index start <> index end <> index scope
    index = Builder.word16LE . fromIntegral
    tag Atom = 0
    tag Call = 1
    tag (Prefix _) = 2
    tag (Infix _ _) = 3
    tag (Postfix _) = 4
    tag (Circumfix _) = 5
