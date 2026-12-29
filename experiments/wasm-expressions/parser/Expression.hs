module Expression (Expr (..), Site (..), Token (..), tokenize, parse, postfix) where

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
-- 保存具体记法，供可选的编辑器输出使用。括号可以延长外层作用域，
-- 但不会改变已完成的内层运算范围。这里统一转为从 0 起算的字符索引。
data Site = Site Int Int Int deriving (Show, Eq)
data Expr = Number String | Apply Entry Site [Expr] deriving (Show, Eq)

apply :: Entry -> Token -> Int -> [Expr] -> Expr
apply e t finish = Apply e (Site (begin t - 1) (end t - 1) (finish - 1))

-- 拆分连写标识符和补隐式运算符时，共用同一个右因子判定。
-- 禁用调用后保留同名的前缀用法。单独的前缀不能让 x-y 改解为 x*(-y)。
factorName :: Grammar -> String -> [Entry] -> Bool
factorName grammar word = any (eligible . form)
  where
    eligible Atom = True
    eligible Call = True
    eligible (Prefix _) = Text.pack word `Set.member` blockedCalls grammar
    eligible _ = False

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
      let options = lookupWord name
      if name == word
        then if factorName grammar name options then Just [name] else Nothing
        else if any ((== Atom) . form) options
          then (name:) <$> factors (drop (length name) word)
          else Nothing
    decimal s = case span isDigit s of
      (whole, '.':rest) -> let (part, after) = span isDigit rest in (whole ++ "." ++ part, after)
      pair -> pair

-- 第二项是本次消费的最后一个词元的右端，不含随后的空白。
type Parsed = Either String (Expr, Int, [Token])

problem :: Token -> String -> Either String a
problem t reason = Left ("第 " ++ show (begin t) ++ " 个字符处" ++ reason)

parse :: Grammar -> String -> Either String Expr
parse grammar source = do
  (tree, _, rest) <- expression 0 (tokenize grammar source)
  case rest of
    [Token _ _ "" _] -> Right tree
    t:_ -> problem t ("预期为运算符或表达式结束，遇到「" ++ spelling t ++ "」")
    [] -> Left "缺少输入结束标记"
  where
    -- 优先级爬升。分组与每个调用参数都从 0 重新开始。
    expression :: Int -> [Token] -> Parsed
    expression minimumPower input = do
      (lhs, edge, rest) <- operand input
      continue Nothing lhs edge rest
      where
        continue blocked lhs edge allTokens@(t:ts) =
          case [e | e <- choices t, follows (form e)] of
            [op@(Entry _ _ (Postfix p))] | p >= minimumPower ->
              continue blocked (apply op t (end t) [lhs]) (end t) ts
            [op] -> combine op t ts
            [] | startsFactor t, Just op <- implicit grammar ->
              combine op (t {end = begin t}) allTokens
            _ -> Right (lhs, edge, allTokens)
          where
            combine op@(Entry _ _ (Infix p assoc)) mark after
              | p < minimumPower = Right (lhs, edge, allTokens)
              | Just p == blocked = problem t "不可连续使用非结合运算符"
              | otherwise = do
                  let next = if assoc == RightAssoc then p else p + 1
                      stop = if assoc == NonAssoc then Just p else Nothing
                  (rhs, finishAt, rest) <- expression next after
                  continue stop (apply op mark finishAt [lhs, rhs]) finishAt rest
            combine _ _ _ = Right (lhs, edge, allTokens)
        continue _ _ _ [] = Left "缺少输入结束标记"

    follows (Infix _ _) = True
    follows (Postfix _) = True
    follows _ = False
    startsFactor t = spelling t == "(" || factorName grammar (spelling t) (choices t)

    operand :: [Token] -> Parsed
    operand [] = Left "缺少输入结束标记"
    operand (t:ts)
      | spelling t == "(" = group ")" ts
      | c:_ <- spelling t, isDigit c || (c == '.' && spelling t /= ".") =
          Right (Number (spelling t), end t, ts)
      | Text.pack (spelling t) `Set.member` blockedCalls grammar, next:_ <- ts, spelling next == "(" =
          problem t "本局未开放此调用记法"
      | Just e <- find ((== Call) . form) (choices t), l:rest <- ts, spelling l == "(" =
          arguments e t [] rest
      | Just e <- find (\entry -> form entry /= Call && not (follows (form entry))) (choices t) =
          case form e of
            Atom -> Right (apply e t (end t) [], end t, ts)
            Prefix p -> unary e t (expression p ts)
            Circumfix close -> unary e t (group close ts)
            _ -> problem t "记法位置错误"
      | any ((== Call) . form) (choices t), next:_ <- ts =
          problem next (spelling t ++ " 后需要左括号 (")
      | otherwise = problem t ("预期为操作数，遇到「" ++ spelling t ++ "」")

    unary e t parsed = do
      (arg, edge, rest) <- parsed
      Right (apply e t edge [arg], edge, rest)
    group close input = do
      (inner, _, rest) <- expression 0 input
      case rest of
        t:ts | spelling t == close -> Right (inner, end t, ts)
        t:_ -> problem t ("缺少右定界符 " ++ close)
        [] -> Left "缺少输入结束标记"

    arguments e name [] (t:ts) | spelling t == ")" = finish e name t [] ts
    arguments e name acc input = do
      (arg, _, rest) <- expression 0 input
      case rest of
        t:_ | spelling t == "," && length acc + 1 >= arity e -> badArity e t
        t:ts | spelling t == "," -> arguments e name (arg:acc) ts
             | spelling t == ")" -> finish e name t (arg:acc) ts
             | otherwise -> problem t "预期为逗号或右括号 )"
        [] -> Left "缺少输入结束标记"
    finish e name t args rest
      | length args == arity e = Right (apply e name (end t) (reverse args), end t, rest)
      | otherwise = badArity e t
    badArity e t = problem t (Text.unpack (function e) ++ " 需要 " ++ show (arity e) ++ " 个参数")

-- 只传稳定 ID、元数和字面量。词表中的运算都经同一个 Apply 分支。
postfix :: Expr -> Text.Text
postfix tree = Text.unwords (emit tree [])
  where
    emit (Number n) rest = Text.pack ('#':n) : rest
    emit (Apply e _ args) rest =
      foldr emit ((Text.cons '@' (function e) <> Text.pack ('/':show (arity e))) : rest) args
