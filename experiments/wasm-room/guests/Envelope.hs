-- 仅用于双连接样例。宿主已校验并重编码为紧凑 JSON。按键提取完整的值，
-- 保留字符串的引号和转义，既不在 payload 中搜身份，也不把数字转为 Double。
module Envelope (Entry, Fields, describe, apply, object, field, isString, strings) where

import Buffer (runBytes)
import Control.Monad (void)
import qualified Data.ByteString.Char8 as B
import qualified Data.Text.Encoding as UTF8
import Foreign (Ptr, Word8)
import Text.ParserCombinators.ReadP hiding (option)

type Entry = Ptr Word8 -> Int -> Int -> Int -> IO Int
type Fields = [(String, String)]

quoted :: ReadP ()
quoted = between (char '"') (char '"') $
  skipMany ((char '\\' *> get) <++ satisfy (\c -> c /= '"' && c /= '\\'))

-- 输入来自宿主，不在这里重新实现 JSON 文法校验。
value :: ReadP ()
value = quoted
    <++ void (between (char '[') (char ']') (sepBy value (char ',')))
    <++ void (between (char '{') (char '}') (sepBy (quoted *> char ':' *> value) (char ',')))
    <++ void (munch1 (\c -> notElem c ",]}[{\""))

parse :: ReadP a -> String -> Either String a
parse p bytes = case readP_to_S (p <* eof) bytes of
  [(x, "")] -> Right x
  _ -> Left "invalid policy envelope"

fields :: ReadP Fields
fields = between (char '{') (char '}') (sepBy pair (char ','))
  where pair = (,) <$> (fst <$> gather quoted) <* char ':' <*> (fst <$> gather value)

object :: String -> Either String Fields
object = parse fields

field :: String -> Fields -> Either String String
field key xs = maybe (Left ("missing " ++ key)) Right (lookup (show key) xs)

isString :: String -> Bool
isString input = parse quoted input == Right ()

strings :: String -> Either String [String]
strings = parse (between (char '[') (char ']') (sepBy (fst <$> gather quoted) (char ',')))

describe :: String -> String -> String -> (String -> Bool) -> Entry
describe input output state check = runBytes 16384 $ \option text ->
  if option == 0 && check (B.unpack (UTF8.encodeUtf8 text))
    then Right $ B.pack $ "{\"abi\":\"room-json/v1\",\"kind\":\"step\",\"preview\":true,"
         ++ (if null state then "" else "\"state\":" ++ show state ++ ",")
         ++ "\"input\":" ++ show input ++ ",\"output\":" ++ show output ++ "}"
    else Left "invalid policy initial state"

apply :: (String -> Fields -> Either String String) -> Entry
apply run = runBytes 16384 $ \offset text -> do
  -- 偏移量以 UTF-8 字节计。只拼接 ASCII 常量和原始 JSON 片段。
  let (state, input) = B.splitAt offset (UTF8.encodeUtf8 text)
  args <- object (B.unpack input)
  reply <- run (B.unpack state) args
  pure (B.pack ("{\"payload\":" ++ reply ++ "}"))
