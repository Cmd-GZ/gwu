{-# LANGUAGE OverloadedStrings #-}
module Grammar
  ( Assoc (..), Form (..), Entry (..), Grammar, decode, implicit, entries
  , identStart, identPart, longest, blockedCalls
  ) where

import Control.Applicative ((<|>))
import Control.Monad (foldM, unless, when)
import Data.Char
  ( GeneralCategory (OtherNumber), generalCategory, isAlpha, isAscii, isAsciiLower
  , isAsciiUpper, isDigit, isPunctuation, isSymbol
  )
import Data.List (nub)
import qualified Data.Map.Strict as Map
import Data.Maybe (fromMaybe)
import qualified Data.Set as Set
import Data.Text (Text)
import qualified Data.Text as Text

data Assoc = LeftAssoc | RightAssoc | NonAssoc deriving (Eq, Show)
data Form = Atom | Call | Prefix Int | Infix Int Assoc | Postfix Int | Circumfix String
  deriving (Eq, Show)
data Entry = Entry { function :: Text, arity :: Int, form :: Form } deriving (Eq, Show)
data Grammar = Grammar
  { entries :: Map.Map Text [Entry]
  , names :: Names
  , blockedCalls :: Set.Set Text
  , implicit :: Maybe Entry
  } deriving Show

-- 同时收录开放与保留的记法。按输入的下一字符查找，避免每个因子
-- 都要逐一比较所有较长的别名。遇到分叉或词尾时返回沿途最后一个完整词。
data Names = Names (Maybe String) (Map.Map Char Names) deriving Show

indexNames :: [Text] -> Names
indexNames = foldr add empty
  where
    empty = Names Nothing Map.empty
    add name = insert word
      where
        word = Text.unpack name
        insert [] (Names _ more) = Names (Just word) more
        insert (c:cs) (Names here more) =
          Names here (Map.alter (Just . insert cs . fromMaybe empty) c more)

longest :: Grammar -> String -> Maybe String
longest grammar = go Nothing (names grammar)
  where
    go previous (Names here more) input =
      let best = here <|> previous
      in case input of
        c:cs | Just next <- Map.lookup c more -> go best next cs
        _ -> best

identStart, identPart :: Char -> Bool
identStart c
  | isAscii c = isAsciiLower c || isAsciiUpper c || c == '_'
  | otherwise = isAlpha c
identPart c = identStart c || isDigit c

-- 只接受完整标识符或连续的标点。小数点、分组与参数分隔符始终保留。
validSymbol :: Text -> Bool
validSymbol s = case Text.uncons s of
  Nothing -> False
  Just (c,cs) | identStart c -> Text.all identPart cs
  _ -> Text.all visible s
  where
    visible x = (isPunctuation x || isSymbol x || generalCategory x == OtherNumber)
                 && x `notElem` ("().,_" :: String)

natural :: Text -> Either String Int
natural s
  | not (Text.null s) && Text.length s <= 3 && Text.all isDigit s =
      let n = Text.foldl' (\v c -> 10 * v + fromEnum c - fromEnum '0') 0 s
      in if n <= 255 then Right n else Left "数值超过 255"
  | otherwise = Left "需要 0 到 255 的整数"

row :: [Text] -> Either String (Text, Entry)
row fields = case fields of
  name:count:spelling:args -> do
    unless (not (Text.null name) && Text.all (\c -> isAscii c && (identPart c || c == '.' || c == '-')) name)
      (Left ("无效函数 ID " ++ Text.unpack name))
    unless (validSymbol spelling) (Left ("无效记法 " ++ Text.unpack spelling))
    n <- natural count
    kind <- case args of
      ["atom"] | n == 0 -> Right Atom
      ["call"] -> Right Call
      ["prefix", p] | n == 1 -> Prefix <$> natural p
      ["infix", p, a] | n == 2 -> Infix <$> natural p <*> assoc a
      ["postfix", p] | n == 1 -> Postfix <$> natural p
      ["circumfix", end] | n == 1 && validSymbol end -> Right (Circumfix (Text.unpack end))
      _ -> Left ("记法或参数个数无效 " ++ Text.unpack name ++ " " ++ Text.unpack spelling)
    Right (spelling, Entry name n kind)
  _ -> Left "无效词表行"
  where
    assoc "left" = Right LeftAssoc
    assoc "right" = Right RightAssoc
    assoc "none" = Right NonAssoc
    assoc _ = Left "无效结合性"

-- 期待操作数与已有左操作数是两个独立位置。只有同一函数的 Call 与
-- Prefix 可共享起始位置，遇到紧随的左括号时优先按调用解析。
compatible :: Entry -> Entry -> Bool
compatible a b = case (form a, form b) of
  (Call, Prefix _) -> function a == function b
  (Prefix _, Call) -> function a == function b
  (x, y) -> follows x /= follows y
  where
    follows (Infix _ _) = True
    follows (Postfix _) = True
    follows _ = False

assemble :: Maybe Text -> [(Text, Bool)] -> [(Text, Entry)] -> Either String Grammar
assemble shorthand reserved rows = do
  table <- foldM insert Map.empty rows
  let ends = [(open, Text.pack end) | (open, Entry _ _ (Circumfix end)) <- rows]
  mapM_ (checkEnd table) ends
  let levels = Map.fromListWith (++) [(p, [a]) | (_, Entry _ _ (Infix p a)) <- rows]
  mapM_ checkLevel (Map.toList levels)
  let index = indexNames (Map.keys table ++ map snd ends ++ map fst reserved)
      hiddenCalls = Set.fromList [s | (s, True) <- reserved]
  op <- case shorthand of
    Nothing -> Right Nothing
    Just s -> do
      mapM_ checkAdjacency (Map.toList table)
      case [e | e@(Entry _ _ (Infix _ _)) <- Map.findWithDefault [] s table] of
        [e] -> Right (Just e)
        _ -> Left ("隐式运算缺少有效的中缀记法 " ++ Text.unpack s)
  Right (Grammar table index hiddenCalls op)
  where
    insert t (s, e) = do
      let existing = Map.findWithDefault [] s t
      unless (all (compatible e) existing)
        (Left ("记法冲突 " ++ Text.unpack s ++ " " ++ unwords (map (Text.unpack . function) (e:existing))))
      Right (Map.insert s (e:existing) t)
    checkEnd t (open, end) = case Map.lookup end t of
      Nothing -> Right ()
      Just [_] | open == end -> Right ()
      _ -> Left ("右定界符冲突 " ++ Text.unpack end)
    checkAdjacency (s, options) =
      when (any (\e -> form e `elem` [Atom, Call]) options && any (follows . form) options)
        (Left ("记法冲突 " ++ Text.unpack s ++ " 同时表示隐式运算的右因子和显式运算"))
    follows (Infix _ _) = True
    follows (Postfix _) = True
    follows _ = False
    checkLevel (p, as) = when (length (nub as) > 1)
      (Left ("同一优先级不能混用不同结合性 " ++ show p))

-- 空行之后全是原始表达式，包括换行、制表符和前导空白。
decode :: Text -> Either String (Grammar, String)
decode request = do
  let (declarations, rest) = Text.breakOn "\n\n" request
  when (Text.null rest) (Left "词表缺少结束空行")
  (header, items) <- case Text.lines declarations of
    [] -> Left "词表缺少版本"
    h:rows -> Right (h, rows)
  shorthand <- case Text.words header of
    ["grammar/v1"] -> Right Nothing
    ["grammar/v1", s] -> Right (Just s)
    _ -> Left "词表版本不匹配"
  (reserved, rows) <- foldM collect ([], []) items
  grammar <- assemble shorthand reserved (reverse rows)
  Right (grammar, Text.unpack (Text.drop 2 rest))
  where
    collect (reserved, acc) line = case Text.words line of
      ["?", name] | validSymbol name -> Right ((name, False):reserved, acc)
      ["?", name, "call"] | validSymbol name -> Right ((name, True):reserved, acc)
      fields -> do
        declaration <- row fields
        Right (reserved, declaration:acc)
