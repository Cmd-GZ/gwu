{-# LANGUAGE ForeignFunctionInterface #-}
module Export where

import Buffer (runUtf8)
import qualified Data.Text as Text
import Foreign (Ptr, Word8)
import Power (Order (..), parsePower, prefix)

foreign export ccall "gwu_parse_pow_prefix_v1" parseGuest
  :: Ptr Word8 -> Int -> Int -> Int -> IO Int

parseGuest :: Ptr Word8 -> Int -> Int -> Int -> IO Int
parseGuest = runUtf8 256 $ \mode text -> do
  order <- case mode of
    0 -> Right LeftAssoc
    1 -> Right RightAssoc
    _ -> Left "invalid associativity"
  either (Left . show) (Right . Text.pack . prefix) (parsePower order (Text.unpack text))
