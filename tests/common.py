"""What the tests of the programs in the robot's containers share: where these programs lie, and how the cases of one file are run.

A file is a few cases, `@case async def …`, and `main()` at its end. They run side by side, because most of their time is waiting.
`python -B tests/<file>.py stop files` runs only these two, and shows what the programs write into their log.
"""
import asyncio,contextlib,gc,importlib.util,logging,os,shutil,subprocess,sys,tempfile,time,traceback,types
from pathlib import Path
ROOT=Path(__file__).resolve().parents[1]
POLICY=Path(os.getenv("LABTWIN_POLICY") or ROOT/"assets/runtime/policy")
HIDDEN={"creationflags":subprocess.CREATE_NO_WINDOW} if os.name=="nt" else {}  # No window on the screen of whoever runs a test.
sys.path.insert(0,str(POLICY))
# Everything that is made while they run lies in one folder, also what the processes make that they start. `main` removes it.
os.environ["TMPDIR"]=tempfile.tempdir=tempfile.mkdtemp(prefix="labtwin-test-")
CASES=[]
NAMED=sys.argv[1:]
if not NAMED:logging.disable()
# Feishu's package loads a module for every call there is, 9700 of them, and that takes ten seconds. The robot uses its long connection only.
if found:=importlib.util.find_spec("lark_oapi"):
    whole,events=types.ModuleType("lark_oapi"),types.ModuleType("lark_oapi.event.dispatcher_handler")
    whole.__path__,whole.__spec__,events.EventDispatcherHandler=[*found.submodule_search_locations],found,object
    sys.modules|={"lark_oapi":whole,events.__name__:events}


def case(f):CASES.append(f);return f


class Faster:
    """asyncio for one of the robot's modules, with a clock that runs ten times as fast, or `times` as fast."""
    def __init__(self,times=10):self.times=times
    def __getattr__(self,name):return getattr(asyncio,name)
    def sleep(self,seconds):return asyncio.sleep(seconds/self.times)
    def timeout(self,seconds):return asyncio.timeout(seconds/self.times)
    def wait(self,tasks,timeout=None,**more):return asyncio.wait(tasks,timeout=timeout and timeout/self.times,**more)


def same(found,wanted):
    if found!=wanted:raise AssertionError(f"{str(found)[:900]!r} is not {str(wanted)[:900]!r}")


async def until(is_so,seconds=10,what=""):
    """Waits for it. What it gives back."""
    end=time.monotonic()+seconds
    while not (found:=is_so()):
        if time.monotonic()>end:raise AssertionError(f"not within {seconds} s: {what or 'what was expected'}")
        await asyncio.sleep(.02)
    return found


def main(start=None):
    """`start`: what all cases share, a function that gives it in an `async with`."""
    async def one(f,given):
        began=time.monotonic()
        try:await f(*given)
        except Exception:
            print(f"BAD  {f.__name__}: {f.__doc__}\n{traceback.format_exc()}",flush=True)
            return False
        print(f"ok   {f.__name__}, {time.monotonic()-began:.1f} s",flush=True)
        return True
    async def everything():
        async with start() if start else contextlib.nullcontext() as shared:
            return all(await asyncio.gather(*(one(f,(shared,) if start else ()) for f in CASES if f.__name__ in NAMED or not NAMED)))
    began=time.monotonic();good=asyncio.run(everything())
    print(f"{Path(sys.argv[0]).stem}: {'passed' if good else 'FAILED'}, {time.monotonic()-began:.1f} s",flush=True)
    gc.collect()  # Closes the databases of the cases. Windows removes no file that is open.
    shutil.rmtree(tempfile.tempdir,ignore_errors=True)
    os._exit(not good)  # The threads of the made-up servers have no end.
