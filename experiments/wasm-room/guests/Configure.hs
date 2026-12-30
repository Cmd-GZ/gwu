{-# LANGUAGE ForeignFunctionInterface #-}
module Configure where

import Envelope
import Motion (motion)

foreign export ccall "gwu_describe_v1" info :: Entry
foreign export ccall "gwu_apply_v1" run :: Entry

info :: Entry
info = describe "motion-patch/v1" "motion/v1" "motion/v1" valid
  where valid raw = either (const False) (const True) (object raw >>= motion)

-- 将局部编辑补成完整提议。授权和整份参数的有效性由另外两个绑定决定。
run :: Entry
run = apply $ \old patch -> do
  current <- object old
  if null patch || any ((`notElem` ["\"max\"", "\"axes\""]) . fst) patch
    then Left "expected a nonempty motion patch"
    else do
      let merged = patch ++ current
      limit <- field "max" merged
      axes <- field "axes" merged
      Right ("{\"max\":" ++ limit ++ ",\"axes\":" ++ axes ++ "}")
