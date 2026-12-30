{-# LANGUAGE OverloadedStrings #-}
module Coordinates (point, pointMeta, vector) where

import Control.Applicative ((<|>))
import Control.Monad (guard)
import qualified Data.Text as T
import Data.Text.Read (decimal)

coordinate :: T.Text -> Maybe Int
coordinate text = do
  let (sign, digits) = case T.stripPrefix "-" text of
        Just rest -> (negate, rest)
        Nothing -> (id, text)
  guard (T.length digits <= 7 && (digits == "0" || not (T.isPrefixOf "0" digits)))
  Right (value, "") <- pure (decimal digits)
  guard (value <= 1000000)
  pure (sign value)

vector :: T.Text -> Maybe (Int, Int)
vector text = do
  pair <- T.stripPrefix "[" text >>= T.stripSuffix "]"
  [a, b] <- pure (T.splitOn "," pair)
  (,) <$> coordinate a <*> coordinate b

pointMeta :: T.Text
pointMeta = "{\"fields\":[{\"id\":\"x\",\"type\":\"integer\",\"default\":0},\
             \{\"id\":\"y\",\"type\":\"integer\",\"default\":0}]}"

-- 宿主已解码并重新编码为紧凑 JSON。这里只接受两个整数字段，顺序不限。
point :: T.Text -> Maybe (Int, Int)
point text = do
  object <- T.stripPrefix "{" text >>= T.stripSuffix "}"
  [a, b] <- pure (T.splitOn "," object)
  let xy first second = do
        x <- T.stripPrefix "\"x\":" first >>= coordinate
        y <- T.stripPrefix "\"y\":" second >>= coordinate
        pure (x, y)
  xy a b <|> xy b a
