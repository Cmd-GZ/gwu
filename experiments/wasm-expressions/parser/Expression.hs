module Expression (Expr (..), Token (..), tokenize, parse, postfix) where

import Data.Char (isDigit, isSpace)
import Data.List (find)
import qualified Data.Map.Strict as Map
import qualified Data.Set as Set
import qualified Data.Text as Text
import Grammar

-- 区间按 Unicode 字符从 1 起算，右端不含。相同拼写保留所有候选记法。
data Token = Token
  { begin :: Int, end :: Int, spelling :: String, choices :: [Entry]
  } deriving Show
data Expr = Number String | Apply Text.Text [Expr] deriving (Show, Eq)

tokenize :: Grammar -> String -> [Token]
tokenize grammar = go 1
  where
    go i [] = [Token i i "" []]
    go i s@(c:cs)
      | isSpace c || c `elem` "\x85\x2028\x2029" = go (i+1) cs
      | identStart c =
          let pair@(word, rest) = span identPart s
          in case factors word of
            Just parts -> emitParts i parts rest
            Nothing -> emit pair
      | isDigit c || c == '.' = emit (decimal s)
      | Just mark <- longest grammar s = emit (mark, drop (length mark) s)
      | otherwise = emit ([c], cs)
      where
        emit (word, rest) =
          let j = i + length word
          in Token i j word (lookupWord word) : go j rest
    lookupWord word = Map.findWithDefault [] (Text.pack word) (entries grammar)
    emitParts i [] rest = go i rest
    emitParts i (word:ws) rest =
      let j = i + length word
      in Token i j word (lookupWord word) : emitParts j ws rest
    -- 优先保留完整标识符。只有最长匹配能把整词拆成若干原子，
    -- 或若干原子跟一个函数名，才允许省略乘号。保留名也参与最长匹配。
    factors word = do
      _ <- implicit grammar
      name <- longest grammar word
      let forms = map form (lookupWord name)
      if name == word
        then if Atom `elem` forms || Call `elem` forms then Just [name] else Nothing
        else if Atom `elem` forms
          then (name:) <$> factors (drop (length name) word)
          else Nothing
    decimal s = case span isDigit s of
      (whole, '.':rest) -> let (part, after) = span isDigit rest in (whole ++ "." ++ part, after)
      pair -> pair

type Parsed = Either String (Expr, [Token])

problem :: Token -> String -> Either String a
problem t reason = Left ("第 " ++ show (begin t) ++ " 个字符处" ++ reason)

parse :: Grammar -> String -> Either String Expr
parse grammar source = do
  (tree, rest) <- expression 0 (tokenize grammar source)
  case rest of
    [Token _ _ "" _] -> Right tree
    t:_ -> problem t ("预期为运算符或表达式结束，遇到「" ++ spelling t ++ "」")
    [] -> Left "缺少输入结束标记"
  where
    -- 优先级爬升。分组与每个调用参数都从 0 重新开始。
    expression :: Int -> [Token] -> Parsed
    expression minimumPower input = do
      (lhs, rest) <- operand input
      continue Nothing lhs rest
      where
        continue blocked lhs allTokens@(t:ts) =
          case [e | e <- choices t, follows (form e)] of
            [Entry name _ (Postfix p)] | p >= minimumPower ->
              continue blocked (Apply name [lhs]) ts
            [op] -> combine op ts
            [] | startsFactor t, Just op <- implicit grammar -> combine op allTokens
            _ -> Right (lhs, allTokens)
          where
            combine (Entry name _ (Infix p assoc)) after
              | p < minimumPower = Right (lhs, allTokens)
              | Just p == blocked = problem t "不可连续使用非结合运算符"
              | otherwise = do
                  let next = if assoc == RightAssoc then p else p + 1
                      stop = if assoc == NonAssoc then Just p else Nothing
                  (rhs, rest) <- expression next after
                  continue stop (Apply name [lhs, rhs]) rest
            combine _ _ = Right (lhs, allTokens)
        continue _ _ [] = Left "缺少输入结束标记"

    follows (Infix _ _) = True
    follows (Postfix _) = True
    follows _ = False
    startsFactor t = spelling t == "(" || any (\e -> form e `elem` [Atom, Call]) (choices t)

    operand :: [Token] -> Parsed
    operand [] = Left "缺少输入结束标记"
    operand (t:ts)
      | spelling t == "(" = group ")" ts
      | c:_ <- spelling t, isDigit c || (c == '.' && spelling t /= ".") =
          Right (Number (spelling t), ts)
      | Text.pack (spelling t) `Set.member` blockedCalls grammar, next:_ <- ts, spelling next == "(" =
          problem t "本局未开放此调用记法"
      | Just e <- find ((== Call) . form) (choices t), l:rest <- ts, spelling l == "(" =
          arguments e [] rest
      | Just e <- find (\entry -> form entry /= Call && not (follows (form entry))) (choices t) =
          case form e of
            Atom -> Right (Apply (function e) [], ts)
            Prefix p -> unary e (expression p ts)
            Circumfix close -> unary e (group close ts)
            _ -> problem t "记法位置错误"
      | any ((== Call) . form) (choices t), next:_ <- ts =
          problem next (spelling t ++ " 后需要左括号 (")
      | otherwise = problem t ("预期为操作数，遇到「" ++ spelling t ++ "」")

    unary e parsed = do
      (arg, rest) <- parsed
      Right (Apply (function e) [arg], rest)
    group close input = do
      (inner, rest) <- expression 0 input
      case rest of
        t:ts | spelling t == close -> Right (inner, ts)
        t:_ -> problem t ("缺少右定界符 " ++ close)
        [] -> Left "缺少输入结束标记"

    arguments e [] (t:ts) | spelling t == ")" = finish e t [] ts
    arguments e acc input = do
      (arg, rest) <- expression 0 input
      case rest of
        t:_ | spelling t == "," && length acc + 1 >= arity e -> badArity e t
        t:ts | spelling t == "," -> arguments e (arg:acc) ts
             | spelling t == ")" -> finish e t (arg:acc) ts
             | otherwise -> problem t "预期为逗号或右括号 )"
        [] -> Left "缺少输入结束标记"
    finish e t args rest
      | length args == arity e = Right (Apply (function e) (reverse args), rest)
      | otherwise = badArity e t
    badArity e t = problem t (Text.unpack (function e) ++ " 需要 " ++ show (arity e) ++ " 个参数")

-- 只传稳定 ID、元数和字面量。词表中的运算都经同一个 Apply 分支。
postfix :: Expr -> Text.Text
postfix tree = Text.unwords (emit tree [])
  where
    emit (Number n) rest = Text.pack ('#':n) : rest
    emit (Apply name args) rest =
      foldr emit ((Text.cons '@' name <> Text.pack ('/':show (length args))) : rest) args
