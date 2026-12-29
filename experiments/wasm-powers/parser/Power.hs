module Power (Order (..), parsePower, prefix) where

import Data.Char (isSpace)
import Data.Word (Word32)
import Text.Parsec hiding (tokens)
import Text.Parsec.String (Parser)

data Order = LeftAssoc | RightAssoc
data Expr = Number Word32 | Pow Expr Expr

-- 这一层只处理语法。可在普通 GHCi 中单独试，不接触 Wasm 内存。
parsePower :: Order -> String -> Either ParseError Expr
parsePower order = parse (spaces *> expression <* eof) "power" . map normalize
  where
    -- 房间按字符从 1 起计数。制表符和换行也只占一个位置。
    normalize c = if isSpace c || c == '\x85' then ' ' else c
    expression = chain atom (Pow <$ symbol '^')
    chain = case order of
      LeftAssoc  -> chainl1
      RightAssoc -> chainr1
    atom = number <|> between (symbol '(') (symbol ')') expression
    symbol c = char c <* spaces

number :: Parser Expr
number = do
  -- 先检查再消费，让超范围整数的错误指向首位。
  digits <- lookAhead (many1 digit) <?> "unsigned integer"
  let value = read digits :: Integer
  if value > toInteger (maxBound :: Word32)
    then fail "integer exceeds u32"
    else Number (fromInteger value) <$ string digits <* spaces

-- 中间表示只由这对模块约定。两种分组会在这里产生不同的序列。
prefix :: Expr -> String
prefix tree = unwords (tokens tree [])
  where
    tokens (Number n) rest = show n : rest
    tokens (Pow a b) rest = "pow" : tokens a (tokens b rest)
