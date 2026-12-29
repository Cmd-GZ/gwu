{-# LANGUAGE OverloadedStrings #-}
module Coordinates (coordinate) where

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
