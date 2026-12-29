"""Who may talk to the robot (audience.py), and what somebody may do with lark-cli from a conversation (office.py). Nobody gets at the words of a chat they are not in."""
import json,re,shlex,tempfile
from common import *
import audience,feishu,office
from made_up_feishu import Feishu
feishu.asyncio=Faster()
REAL,office.IDS=office.IDS,re.compile(r"\b(?:oc|omt?)_[A-Za-z0-9_-]+")  # The made-up Feishu has short ids.
ANNA={"open_id":"ou_anna","chat_id":"oc_room"}  # In a group with Ben. She is not in oc_secret, and oc_ben is Ben's own chat.


@contextlib.contextmanager
def there():
    """A made-up Feishu with a word in every chat, and the robot's way to it."""
    made=Feishu();f=feishu.Feishu({"FEISHU_APP_ID":made.app,"FEISHU_APP_SECRET":made.secret,"FEISHU_DOMAIN":made.url})
    f.ids={k:made.say(who,"oc_"+chat,"x") for k,who,chat in (("here","ou_ben","room"),("secret","ou_ben","secret"),("private","ou_ben","ben"),("topic","ou_anna","topics"),("mine","ou_anna","anna"))}
    f.ids|={"thread":made.messages[f.ids["topic"]]["thread_id"],"other":"omt_1"};made.messages[f.ids["secret"]]["thread_id"]="omt_1"
    yield made,f


async def asks(f,line,stdin=None,who=ANNA):
    """What comes of a call: the call as it is made, an answer of the robot's own, or its no."""
    try:said=await office.allow(f,who,shlex.split(line.format(**f.ids)) if isinstance(line,str) else line,stdin)
    except feishu.Refused as e:return "no",str(e)
    return ("print",said["print"]) if "print" in said else ("yes",said["argv"])


async def all_of(f,wanted,lines,**more):
    bad=[(l,found) for l,found in zip(lines,await asyncio.gather(*(asks(f,l,**more) for l in lines))) if found[0]!=wanted]
    same(bad,[])


@case
async def open_to_her():
    """Documents, calendars and the like are between Feishu and the robot. In the chats she is in, she can do everything."""
    with there() as (made,f):
        await all_of(f,"yes",["","--help","--version","im","im --help","im messages --help","im +chat-list -h","im messages forward --help","help im","api --help","skills list","skills read lark-im","schema im.messages.create","whoami",
            "docs +create --title Plan --markdown @plan.md","docs +fetch --doc https://x.feishu.cn/docx/abc --as bot","drive +member-add --token https://x.feishu.cn/docx/abc --member-type openid --member-id ou_ben --perm full_access --yes",
            "calendar +create --summary 组会 --start 2026-12-29T10:00:00+08:00 --attendee-ids ou_ben,oc_room","base +record-list --base-token b --table-id t --format csv","sheets +cells-set --values @v.json",
            "api GET contact/v3/scopes","api POST /open-apis/docx/v1/documents --data @new.json","api GET https://open.feishu.cn/open-apis/calendar/v4/calendars --params -",
            "im +chat-messages-list --chat-id oc_room --page-size 50","im +chat-messages-list --chat-id=oc_topics","im +chat-members-list --chat-id oc_room","im +messages-mget --message-ids {here},{topic}","im +threads-messages-list --thread {thread}",
            "im +messages-resources-download --message-id {here} --file-key f --type file --output a.pdf","im messages forward --message-id {here} --receive-id oc_topics --receive-id-type chat_id","im +messages-reply --message-id {here} --text 好 --reply-in-thread",
            "im +messages-send --user-id ou_cleo --text 你好","im +messages-send --chat-id oc_topics --markdown -","im images create --image a.png","im files create --file a.pdf --data '{{\"file_type\":\"pdf\"}}'","im +chat-create --name 新群 --users ou_ben",
            "im reactions create --message-id {here} --data '{{\"reaction_type\":{{\"emoji_type\":\"OK\"}}}}'","api GET im/v1/chats/oc_room/announcement","api PATCH /open-apis/im/v1/messages/{here} --data '{{}}'"])
        await all_of(f,"yes",["im +chat-messages-list --chat-id oc_anna","im +messages-mget --message-ids {mine}"],who={"open_id":"ou_anna","chat_id":"oc_anna"})  # Her own chat, from there.
        said=await office.allow(f,ANNA,["docs","+create"],"text");assert said["argv"]==["docs","+create"] and said["token"] in made.tokens and (said["app"],said["brand"])==("cli_madeup","feishu"),said


@case
async def closed_to_her():
    """The robot's identity, other people's chats, and whatever does not say which chat it means."""
    with there() as (made,f):
        await all_of(f,"no",["auth login","auth status --help","config show","profile list","event consume im.message.receive_v1","update","doctor",
            *(f"im +chat-messages-list --chat-id oc_{c}" for c in ("secret","ben","anna","away","nowhere")),"im +chat-messages-list --user-id ou_ben","im +chat-messages-list",
            "im +messages-mget --message-ids {here},{secret}","im +messages-mget --message-ids {private}","im +messages-mget --message-ids {mine}","im +messages-mget --message-ids om_nothing","im +threads-messages-list --thread {other}","im +threads-messages-list --thread omt_none",
            "im +messages-send --chat-id oc_secret --text x","im +messages-search --query x","im +messages-search --query {here}","im +messages-search --query x --chat-id ''","im messages","im pins list",
            "calendar +create --attendee-ids oc_secret","drive +member-add --token t --member-type openchat --member-id oc_secret --yes","drive +search --chat-ids oc_room,oc_secret",
            "api GET im/v1/chats","api GET /open-apis/im/v1/messages --params '{{\"container_id\":\"oc_room\"}}'","api POST im/v2/chats/search --data '{{}}'","api POST message/v4/batch_send --data '{{}}'","api GET chat/v4/list","api GET im/v1/chats/oc_secret","api GET"])


@case
async def ids():
    """The om_rabi of somebody's code is no id of Feishu. What is long and has a digit counts as one."""
    same(REAL.findall("om_rabi oc_detuning_max_2 oc_a0553eda9014c201e6969b478895c230 om_x100b52b0a2ecd0a0c2d,omt_d4be107c616aed9c"),["oc_detuning_max_2","oc_a0553eda9014c201e6969b478895c230","om_x100b52b0a2ecd0a0c2d","omt_d4be107c616aed9c"])

@case
async def ways_round():
    """The same, written so that one has to look twice: an option given two times, before the command, or empty, addresses and JSON in other letters, a file in the place of the text."""
    enc="".join(f"%{ord(c):02x}" for c in "oc_secret");double=enc.replace("%","%25");u="".join(f"\\u{ord(c):04x}" for c in "oc_secret")
    with there() as (made,f):
        await all_of(f,"no",[["im","+chat-messages-list","--chat-id","oc_room","--chat-id","oc_secret"],["im","+chat-messages-list","--chat-id=oc_room","--chat-id=oc_secret"],["im","--format","json","+chat-list"],["--profile","x","im","+chat-list"],["--profile=x","im","+chat-list"],
            ["im","","+chat-list","--query","oc_room"],["","im","+chat-list"],["api","--params","{}","GET","im/v1/chats"],["api","GET","","im/v1/chats"],
            *(["api","GET",address] for address in ("open-apis/im/v1/chats/"+enc,"open-apis/im/v1/chats/"+double,"im%2Fv1%2Fchats","/open-apis/%69m/v1/chats","IM/V1/chats","contact/v3/../../im/v1/chats","contact/v3/%2e%2e/%2e%2e/im/v1/chats","open-apis//im/v1/chats",
                "https://open.feishu.cn/open-apis/im/v1/chats","im/v1/chats?x=oc_room","im/v1/chats%3fx=/oc_room","im/v1/chats/oc_room/../oc_secret","im/v1/chats/oc_room%2f%2e%2e%2foc_secret")),
            ["api","GET","im/v1/chats/oc_room/x","--params",'{"chat_id":"%s"}'%u],["im","pins","list","--params",'{"chat_id":"oc_room","chat_id":"oc_secret"}'],["im","pins","list","--params",'{"chat_id":"%s"}'%u],["im","pins","list","--params",'{"chat_id":"oc\\u005fsecret"}'],
            ["im","pins","list","--params","@p.json"],["im","pins","list","--params=@p.json","--chat-id","oc_room"],["im","messages","forward","--message-id",f.ids["here"],"--data","@d.json"],["im","+chat-messages-list","--chat-id","oc_room","--params","@p.json"]])
        for wanted,given,argv in (("no",'{"chat_id":"oc_secret"}',["im","pins","list","--params","-"]),("no",'{"chat_id":"oc_\\u0073ecret"}',["im","pins","list","--chat-id","oc_room","--params","-"]),
                ("no",'{"x":"oc_ben"}',["api","GET","im/v1/chats/oc_room/members","--params","-"]),("yes",'{"chat_id":"oc_room"}',["im","pins","list","--params","-"])):await all_of(f,wanted,[argv],stdin=given)


@case
async def lists_and_searches():
    """Feishu would list every group of the robot, and search in all of them."""
    with there() as (made,f):
        for line in ("im +chat-list","im +chat-search --query 课题","im +chat-list --page-all --format json"):kind,said=await asks(f,line);assert kind=="print" and [c["chat_id"] for c in json.loads(said)["data"]["chats"]]==["oc_room","oc_topics"],said
        for rest in (["--query","x","--chat-id","oc_room","--chat-id",""],["--query","x","--chat-id=oc_room","--chat-id="],["--chat-id","oc_room","--query"],["--query","--chat-id","oc_room"]):
            kind,argv=await asks(f,["im","+messages-search",*rest]);assert kind=="yes" and argv[2]=="--chat-id=oc_room" and not any("--chat-id" in a for a in argv[3:]),argv


@case
async def in_doubt():
    """Who has left the group, or cannot be looked up, gets nothing. No answer of Feishu is no yes either."""
    with there() as (made,f):
        made.chats["oc_room"]["members"].remove("ou_anna");made.fail("im/v1/chats/oc_topics",1,code=99991672)
        await all_of(f,"no",["im +chat-messages-list --chat-id oc_room","im +chat-messages-list --chat-id oc_topics"],who={"open_id":"ou_anna","chat_id":"oc_anna"})
        made.fail("im/v1/chats/oc_secret",99,status=502)
        try:found=await asks(f,"im +chat-messages-list --chat-id oc_secret")
        except OSError:return
        raise AssertionError(found)


@case
async def who_may_talk():
    """members.json, as the window of LabTwin writes it. Broken, or written for a robot of another owner, it opens nothing."""
    home=Path(tempfile.mkdtemp());audience.FILE=home/"members.json";(home/".env").write_text("FEISHU_ALLOWED_USERS=ou_owner, ou_old\n");feishu.settings.__defaults__=(home/".env",);os.environ["LABTWIN_OWNER_KEY"]="k1"
    base=dict(issuer="k1",users=["ou_anna"],operators=["ou_op"],admins=["ou_ad"],blocked=["ou_bad","ou_old"],groups=["oc_room"],tenant="")
    def look(rules,yes,no):
        if rules is not None:audience.FILE.write_text(rules if isinstance(rules,str) else json.dumps(rules))
        same([x for x in yes if not audience.permitted(*x)]+[x for x in no if audience.permitted(*x)],[])
    look(None,[("ou_owner",)],[("ou_anna","oc_room","group","t")])
    look(base,[("ou_owner","oc_p","p2p"),("ou_anna","oc_p","p2p","t"),("ou_op",),("ou_ad",),("ou_new","oc_room","group","t")],
        [("ou_bad","oc_room","group","t"),("ou_old","oc_p","p2p","t"),("ou_new","oc_else","group","t"),("ou_new","oc_p","p2p","t"),("","oc_room","group","t"),(None,"oc_room")])
    look(base|{"users":[],"tenant":"t"},[("ou_x","oc_p","p2p","t"),("ou_x","oc_p","p2p")],[("ou_x","oc_q","p2p"),("ou_y","oc_p","p2p","other"),("ou_z","oc_p","p2p",""),("ou_bad","oc_p","p2p","t")])  # The whole organisation.
    for broken in (base|{"issuer":"k2"},base|{"users":"ou_anna"},"{"):look(broken,[("ou_owner",)],[("ou_anna",)])
    audience.FILE.write_text(json.dumps(base|{"tenant":"t"}));same([audience.heard("cli_other",*x,robot=True) for x in (("oc_room",""),("oc_else","t"),("oc_else","u"))],[True,True,False])


main()
