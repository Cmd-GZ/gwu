-- 连续两局的测试装配。复用宿主的严格 JSON 解码，只解析此处需要的数据。
module Round where

import Buffer (runBytes)
import Control.Monad (unless)
import Coordinates (vector)
import qualified Data.ByteString.Char8 as B
import Data.Char (isDigit)
import qualified Data.Text as T
import qualified Data.Text.Encoding as UTF8
import Envelope
import Text.Read (readMaybe)

type Point = (Int, Int)
data Phase = Waiting | Ready | Running | Paused | Settled deriving (Eq, Show)
data Round = Round
  { owner :: String  -- 已经转义并带引号的 JSON 字符串
  , number :: Int
  , phase :: Phase
  , online :: Int
  , position :: Point
  , velocity :: Point
  , remaining :: Int
  , score :: Maybe Integer
  } deriving Eq

natural :: (Read a, Integral a) => String -> Either String a
natural raw
  | length raw <= 16 && all isDigit raw, Just n <- readMaybe raw
  , n >= 0 && show (toInteger n) == raw = Right n
  | otherwise = Left "expected a nonnegative integer"

parseRound :: String -> Either String Round
parseRound raw = do
  fields <- object raw
  let get key = field key fields
      point key = get key >>= maybe (Left "invalid vector") Right . vector . T.pack
  host <- get "owner"
  unless (length fields == 8 && isString host) (Left "invalid round")
  tag <- get "phase"
  p <- case [v | v <- [Waiting, Ready, Running, Paused, Settled], show (show v) == tag] of
    [v] -> Right v
    _ -> Left "unknown phase"
  points <- get "score" >>= \s -> if s == "null" then Right Nothing else Just <$> natural s
  Round host <$> (get "round" >>= natural) <*> pure p <*> (get "online" >>= natural)
             <*> point "position" <*> point "velocity" <*> (get "remaining" >>= natural)
             <*> pure points

initial :: String -> Bool
initial raw = case parseRound raw of
  Right r -> number r == 0 && phase r == Waiting && online r == 0
             && position r == (0,0) && velocity r == (0,0)
             && remaining r == 0 && score r == Nothing
  _ -> False

vec :: Point -> String
vec (x,y) = show [x,y]

encode :: Round -> String
encode r = "{\"owner\":" ++ owner r ++ ",\"round\":" ++ show (number r)
  ++ ",\"phase\":" ++ show (show (phase r)) ++ ",\"online\":" ++ show (online r)
  ++ ",\"position\":" ++ vec (position r) ++ ",\"velocity\":" ++ vec (velocity r)
  ++ ",\"remaining\":" ++ show (remaining r)
  ++ ",\"score\":" ++ maybe "null" show (score r) ++ "}"

publish :: Round -> String
publish r = let body = encode r in "{\"next\":" ++ body ++ ",\"payload\":" ++ body ++ "}"

-- 父组件在一次私有调用后重新读取状态，写入与发布仍在同一步内。
entry :: (Round -> Fields -> Either String String) -> Entry
entry f = runBytes 16384 $ \split text -> do
  let (state, args) = B.splitAt split (UTF8.encodeUtf8 text)
  r <- parseRound (B.unpack state)
  input <- object (B.unpack args)
  B.pack <$> f r input

checkNumber :: Round -> Fields -> Either String ()
checkNumber r args = do
  expected <- field "round" args >>= natural
  unless (expected == number r) (Left "stale round")

parent :: String -> String -> String -> String -> Entry
parent kind signature port contract = runBytes 16384 $ \option text ->
  if option /= 0 || not (initial (B.unpack (UTF8.encodeUtf8 text)))
    then Left "invalid initial round"
    else Right $ B.pack $ "{\"abi\":\"room-call/v1\",\"kind\":\"" ++ kind
      ++ "\",\"state\":\"round/v1\",\"output\":\"round/v1\"," ++ signature
      ++ ",\"requires\":[{\"id\":\"" ++ port ++ "\"," ++ contract ++ "}]}"
