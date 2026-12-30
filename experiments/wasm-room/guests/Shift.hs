{-# LANGUAGE ForeignFunctionInterface #-}
{-# LANGUAGE OverloadedStrings #-}
module Shift where

import Buffer (runUtf8)
import Coordinates (point, pointMeta, vector)
import qualified Data.Text as T
import Foreign (Ptr, Word8)

foreign export ccall "gwu_describe_v1" describe :: Ptr Word8 -> Int -> Int -> Int -> IO Int
foreign export ccall "gwu_apply_v1" apply :: Ptr Word8 -> Int -> Int -> Int -> IO Int
foreign export ccall "gwu_resume_v1" resume :: Ptr Word8 -> Int -> Int -> Int -> IO Int

describe :: Ptr Word8 -> Int -> Int -> Int -> IO Int
describe = runUtf8 16384 $ \option state ->
  if option == 0 && vector state /= Nothing
    then Right $ "{\"abi\":\"room-call/v1\",\"kind\":\"step\",\"state\":\"vec2i/v1\",\
                 \\"input\":\"point/v1\",\"output\":\"vec2i/v1\",\"preview\":true,\
                 \\"requires\":[{\"id\":\"x\",\"input\":\"vec2i/v1\",\"output\":\"vec2i/v1\"},\
                 \{\"id\":\"y\",\"input\":\"vec2i/v1\",\"output\":\"vec2i/v1\",\"optional\":true}],\
                 \\"meta\":" <> pointMeta <> "}"
    else Left "invalid vec2i/v1 initial state"

-- 有效位置只含 ASCII，字节偏移与字符偏移相同。每次恢复都要重新读取候选位置。
withPosition :: (T.Text -> T.Text -> Either String T.Text)
             -> Ptr Word8 -> Int -> Int -> Int -> IO Int
withPosition run = runUtf8 16384 $ \split bytes ->
  let (state, input) = T.splitAt split bytes
  in case vector state of
    Nothing -> Left "invalid vec2i/v1 state"
    Just _ -> run state input

-- context 只在本次请求中流转，分别记录原位置、已请求的位移和两种后续选择。
call :: T.Text -> T.Text -> [Int] -> [Int] -> T.Text
call slot state delta pending =
  let step = T.pack (show delta)
  in "{\"call\":\"" <> slot <> "\",\"input\":" <> step
     <> ",\"context\":[" <> state <> "," <> step <> "," <> T.pack (show pending) <> "]}"

finishY :: T.Text -> Int -> T.Text
finishY state 0 = "{\"payload\":" <> state <> "}"
finishY state dy = call "y" state [0, dy] [0, dy]

apply :: Ptr Word8 -> Int -> Int -> Int -> IO Int
apply = withPosition $ \state input -> case point input of
  Nothing -> Left "expected point/v1"
  Just (0, dy) -> Right (finishY state dy)
  Just (dx, dy) -> Right (call "x" state [dx, 0] [dy, 0])

takePair :: T.Text -> T.Text -> Either String ((Int, Int), T.Text)
takePair prefix input = do
  body <- maybe (Left "missing context") Right (T.stripPrefix prefix input)
  let (pair, rest) = T.breakOn "]" body
  value <- maybe (Left "invalid context") Right (vector (pair <> "]"))
  pure (value, T.drop 1 rest)

resume :: Ptr Word8 -> Int -> Int -> Int -> IO Int
resume = withPosition $ \state input -> do
  -- 宿主传入紧凑 JSON。回执可在 context 前或后，且必须与当前可见位置一致。
  let (before, context) = T.breakOn "\"context\":" input
  ((x,y), afterOrigin) <- takePair "\"context\":[" context
  ((dx,dy), afterStep) <- takePair "," afterOrigin
  ((pending,fallback), after) <- takePair "," afterStep
  -- 允许同一轴改用加法或减法。只比较子组件回执会漏掉另一字段恰好同值的情况。
  let position = vector state
      moved = position `elem` [Just (x+dx, y+dy), Just (x-dx, y-dy)]
      payload = "\"payload\":" <> state
  case (before, after) of
    ("{", "]}") | fallback /= 0 && position == Just (x,y) ->
      Right (call "x" state [0, fallback] [0, 0])
    ("{", _) | moved && after == "]," <> payload <> "}" -> Right (finishY state pending)
    (_, "]}") | moved && before == "{" <> payload <> "," -> Right (finishY state pending)
    _ -> Left "child result does not match vec2i/v1 state"
