-- motion/v1 的可表示范围。某间房间允许选取的数值范围由 CheckMotion 决定。
module Motion (motion) where

import Data.Char (isDigit)
import Envelope (Fields, field)

motion :: Fields -> Either String (Int, String)
motion args = do
  raw <- field "max" args
  axes <- field "axes" args
  if length args == 2 && not (null raw) && length raw <= 7 && all isDigit raw
     && axes `elem` ["\"x\"", "\"y\"", "\"xy\""]
    then Right (read raw, axes)
    else Left "expected motion/v1"
