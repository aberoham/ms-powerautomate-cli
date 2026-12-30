"""The scenarios. To add one, write a function here and say with `scenario` whether it writes.

A step is a whole `paflow` command, and the exit code that it should have. `run.py` fills in `{env}`, `{env_name}`,
`{flow}`, `{flow_name}`, `{solution}`, `{default_env}`, `{bare_flow}`, `{run_flow}`, `{run}`, `{bound_flow}`, `{org}`, the organisation as `org:<host>`, `{digest}`, which is that of the last `--dry-run`, and `{unknown}`, an id that nothing has, `{person}`, the id in Entra of whoever is signed in, `{out}`, a file that is not there yet, `{saved}`, a file that
stays until the scenario ends, and `{changed}`, the definition in it with another text in its one `Compose` action: no value of a tenant is in this file. `{variable}` is the variable, and `{first}` and `{second}` are files with the two of `VALUE_TEXTS`.
`{reference}` is the connection reference, and `{first_connection}` and `{second_connection}` are what it is bound to in turn. A command or an answer that is
new here needs its fields in `tables.py` too.
"""

import re

ALL = {}


def scenario(writes, application=False, undo=None):
    """`application` is for one that an application runs, which signed in as itself. `undo` puts back what the scenario
    changed, when it stops in the middle."""
    def add(function):
        function.writes, function.application, function.undo = writes, application, undo
        ALL[function.__name__] = function
        return function
    return add


@scenario(writes=False)
def env_list(paflow):
    paflow("env", "list")


@scenario(writes=False)
def env_get(paflow):
    paflow("env", "get", "{env}")
    paflow("env", "get", "{env_name}")
    paflow("env", "get", "{unknown}", expect=1)


@scenario(writes=False)
def flow_list(paflow):
    paflow("flow", "list", "{env}")
    paflow("flow", "list", "{env}", "--source", "dataverse")
    paflow("flow", "list", "{env}", "--source", "ppapi")
    paflow("flow", "list", "{env}", "--source", "all")


@scenario(writes=False)
def flow_get(paflow):
    paflow("flow", "get", "{env}", "{flow}")
    paflow("flow", "get", "{env}", "service:{flow}")
    paflow("flow", "get", "{env}", "workflow:{flow}")
    paflow("flow", "get", "{env}", "{flow_name}")
    paflow("flow", "get", "{env}", "service:{flow}", "--source", "dataverse")
    paflow("flow", "get", "{env}", "workflow:{flow}", "--source", "service")
    paflow("flow", "get", "{env}", "{unknown}", expect=1)
    paflow("flow", "get", "{env}", "workflow:{unknown}", expect=1)


@scenario(writes=False)
def doctor(paflow):
    paflow("doctor")
    paflow("doctor", "--env", "{env}")


@scenario(writes=False)
def run_list(paflow):
    """The names of the actions and of the trigger are those of `run-flow.json`."""
    flow = ("{env}", "workflow:{run_flow}")
    paflow("run", "list", *flow)
    paflow("run", "list", *flow, "--status", "failed", "--limit", "1")
    paflow("run", "list", *flow, "--status", "running")
    paflow("run", "get", *flow, "{run}")
    paflow("run", "get", *flow, "{unknown}", expect=1)
    paflow("trigger", "list", *flow)
    paflow("trigger", "history", *flow, "manual")
    paflow("trigger", "history", *flow, "nothing", expect=1)


@scenario(writes=False)
def run_actions(paflow):
    flow = ("{env}", "workflow:{run_flow}", "{run}")
    paflow("run", "actions", *flow)
    paflow("run", "actions", *flow, "--repetitions", "Loop")
    paflow("run", "actions", *flow, "--repetitions", "Inner_fails_on_two")
    paflow("run", "actions", *flow, "--repetitions", "Big", expect=1)
    paflow("run", "actions", *flow, "--repetitions", "nothing", expect=1)


@scenario(writes=False)
def run_copy(paflow):
    """The runs have to be in Dataverse already, some 25 minutes after they ended."""
    flow = ("{env}", "workflow:{run_flow}")
    for source in ("dataverse", "ppapi"):
        paflow("run", "list", *flow, "--source", source, expect=4)
        paflow("run", "list", *flow, "--source", source, "--status", "succeeded", "--accept-lossy")
        paflow("run", "list", "{env}", "workflow:{unknown}", "--source", source, expect=1)


@scenario(writes=False)
def solutions(paflow):
    paflow("solution", "list", "{env}")
    paflow("solution", "flows", "{env}", "{solution}")
    paflow("solution", "flows", "{env}", "{unknown}", expect=1)
    paflow("connref", "list", "{env}")
    paflow("envvar", "list", "{env}")
    paflow("envvar", "list", "{env}", "--show-values")


@scenario(writes=False)
def connections(paflow):
    paflow("connection", "list", "{env}")
    for flow in ("service:{bound_flow}", "workflow:{bound_flow}"):
        paflow("flow", "connections", "{env}", flow)
        paflow("flow", "owners", "{env}", flow)
    paflow("flow", "connections", "{env}", "service:{flow}")
    paflow("flow", "owners", "{default_env}", "service:{bare_flow}")


@scenario(writes=False)
def admin(paflow):
    """Needs a sign-in at admin-read or admin-write."""
    paflow("admin", "flow", "list", "{env}")
    paflow("admin", "flow", "list", "{default_env}", "--details")
    paflow("admin", "flow", "list", "{default_env}", "--deleted")
    paflow("admin", "flow", "overview", "{env}", "--flow", "workflow:{run_flow}", "--flow", "workflow:{bound_flow}")
    paflow("admin", "flow", "overview", "{default_env}", "--limit", "2")
    paflow("admin", "flow", "get", "{env}", "workflow:{bound_flow}")
    paflow("admin", "flow", "owners", "{env}", "workflow:{bound_flow}")
    paflow("admin", "flow", "uses", "{env}", "--connector", "shared_msnweather")
    paflow("admin", "run", "list", "{env}", "workflow:{run_flow}")


@scenario(writes=False)
def run_content(paflow):
    flow = ("{env}", "workflow:{run_flow}", "{run}")
    paflow("run", "content", *flow, "Zebra_first", "--output", "--out", "{out}")
    paflow("run", "content", *flow, "Inner", "--output", "--repetition", "000001", "--out", "{out}")
    paflow("run", "content", *flow, "Inner", "--output", "--out", "{out}", expect=1)
    paflow("run", "content", *flow, "Secure", "--output", "--out", "{out}", expect=1)


@scenario(writes=True)
def flow_disable(paflow):
    """Both flows must be on, and both are off afterwards."""
    for flow in (("{env}", "workflow:{flow}"), ("{default_env}", "service:{bare_flow}")):
        paflow("flow", "disable", *flow, "--dry-run")
        paflow("flow", "disable", *flow, expect=3)
        paflow("flow", "disable", *flow, "--yes")
        paflow("flow", "disable", *flow, "--yes")


@scenario(writes=True)
def admin_disable(paflow):
    """Needs a sign-in at admin-write. Both flows must be on. A team in Dataverse owns the first, so that it is not the account's own."""
    paflow("flow", "disable", "{env}", "workflow:{flow}", "--dry-run", expect=1)
    for flow in (("{env}", "workflow:{flow}"), ("{default_env}", "service:{bare_flow}")):
        paflow("admin", "flow", "disable", *flow, "--dry-run")
        paflow("admin", "flow", "disable", *flow, expect=3)
        paflow("admin", "flow", "disable", *flow, "--yes")
        paflow("admin", "flow", "disable", *flow, "--yes")


def turned_on_and_off(paflow, *command):
    for flow, more in ((("{env}", "workflow:{flow}"), ()),
                       (("{default_env}", "service:{bare_flow}"), ("--accept-unconditional",))):
        paflow(*command, "enable", *flow, "--dry-run")
        paflow(*command, "enable", *flow, "--yes", expect=3)
        paflow(*command, "enable", *flow, "--yes", "--expect-digest", "{digest}", *more)
        paflow(*command, "disable", *flow, "--dry-run")
        paflow(*command, "disable", *flow, "--yes")


@scenario(writes=True)
def flow_enable(paflow):
    """Both flows must be off, start by hand alone, and are off afterwards."""
    turned_on_and_off(paflow, "flow")


@scenario(writes=True)
def admin_enable(paflow):
    """Needs a sign-in at admin-write. Both flows must be off, start by hand alone, and are off afterwards."""
    turned_on_and_off(paflow, "admin", "flow")


def beside_the_time(content):
    """A comparison without the time of the last change, which stands in the content on the flow service."""
    return [one for one in content if one["path"] != "$.lastModifiedTime"]


def one_text(content):
    """Whether a comparison names the text of one action, and nothing else."""
    content = beside_the_time(content)
    return len(content) == 1 and content[0]["change"] == "changed" and re.fullmatch(
        r"\$(?:\.properties)?\.definition\.actions(\.\w+|\['[^']+'\])\.inputs", content[0]["path"]) is not None


WITH_ROW, WITHOUT_ROW = ("{env}", "workflow:{flow}"), ("{default_env}", "service:{bare_flow}")


def replaced(paflow, file, other, flow=WITH_ROW, more=()):
    """The flow has the definition of `other`, and then that of `file`."""
    same = {"same": True, "content": []} if flow == WITH_ROW else {"name": None, "state": None, "content": lambda content: not beside_the_time(content)}
    paflow("flow", "update", *flow, "--definition", file, "--dry-run")
    # The digest holds the state of this plan. So if nobody had changed the flow by now, nobody has when it is replaced.
    paflow("flow", "diff", *flow, other, shows=same)
    paflow("flow", "update", *flow, "--definition", file, "--yes", expect=3)
    paflow("flow", "update", *flow, "--definition", file, "--yes", "--expect-digest", "{digest}", *more)
    paflow("flow", "diff", *flow, file, shows=same)
    paflow("flow", "diff", *flow, other, shows={"same": False, "content": one_text})
    paflow("flow", "update", *flow, "--definition", file, "--yes", shows={"write": "not_needed"})


def its_own_again(paflow):
    """The stop can have come after the flow had its own definition again."""
    if not paflow("flow", "diff", *WITH_ROW, "{saved}")["results"]["same"]:
        replaced(paflow, "{saved}", "{changed}")


@scenario(writes=True, undo=its_own_again)
def flow_update(paflow):
    """The flow with a row must be off, and have one `Compose` action with a text in it. It has its own definition again afterwards."""
    paflow("flow", "definition", *WITH_ROW, "--source", "dataverse", "--out", "{saved}")
    replaced(paflow, "{changed}", "{saved}")
    replaced(paflow, "{saved}", "{changed}")


ACCEPTED = ("--accept-unconditional",)


def its_own_again_without_a_row(paflow):
    found = paflow("flow", "diff", *WITHOUT_ROW, "{saved}")["results"]
    if beside_the_time(found["content"]) or found["name"] or found["state"]:
        replaced(paflow, "{saved}", "{changed}", WITHOUT_ROW, ACCEPTED)


@scenario(writes=True, undo=its_own_again_without_a_row)
def flow_update_without_row(paflow):
    """The same for the flow without a row."""
    paflow("flow", "definition", *WITHOUT_ROW, "--out", "{saved}")
    replaced(paflow, "{changed}", "{saved}", WITHOUT_ROW, ACCEPTED)
    replaced(paflow, "{saved}", "{changed}", WITHOUT_ROW, ACCEPTED)


def co_owner(paflow, what):
    change = ("admin", "flow", what, "{env}", "workflow:{flow}", "--user", "{person}")
    paflow(*change, "--dry-run")
    paflow(*change, "--yes", expect=3)
    paflow(*change, "--yes", "--expect-digest", "{digest}", "--accept-unconditional", shows={"write": "applied"})
    paflow(*change, "--yes", shows={"write": "not_needed"})


@scenario(writes=True, undo=lambda paflow: co_owner(paflow, "remove-co-owner"))
def admin_co_owner(paflow):
    """Needs a sign-in at admin-write. The flow with a row must be off and belong to somebody else, such as an application made for tests. The
    person who is signed in becomes a co-owner of it, and is none afterwards."""
    co_owner(paflow, "add-co-owner")
    co_owner(paflow, "remove-co-owner")


def set_to(paflow, file):
    change = ("envvar", "set", "{env}", "{variable}", "--value-file", file)
    paflow(*change, "--dry-run")
    paflow(*change, "--yes", expect=3)
    paflow(*change, "--yes", "--expect-digest", "{digest}", shows={"write": "applied"})
    paflow(*change, "--yes", shows={"write": "not_needed"})


@scenario(writes=True, undo=lambda paflow: set_to(paflow, "{first}"))
def envvar_set(paflow):
    """The variable holds the first of `VALUE_TEXTS`, and holds it again afterwards."""
    paflow("envvar", "set", "{env}", "{variable}", "--value-file", "{first}", "--yes", shows={"write": "not_needed"})
    set_to(paflow, "{second}")
    set_to(paflow, "{first}")


def bound_to(paflow, connection):
    change = ("connref", "bind", "{env}", "{reference}", "--connection", connection)
    paflow(*change, "--dry-run")
    paflow(*change, "--yes", expect=3)
    paflow(*change, "--yes", "--expect-digest", "{digest}", shows={"write": "applied"})
    paflow(*change, "--yes", shows={"write": "not_needed"})


@scenario(writes=True, undo=lambda paflow: bound_to(paflow, "{first_connection}"))
def connref_bind(paflow):
    """The reference is bound to the first connection, and is again afterwards."""
    paflow("connref", "bind", "{env}", "{reference}", "--connection", "{first_connection}", "--yes", shows={"write": "not_needed"})
    bound_to(paflow, "{second_connection}")
    bound_to(paflow, "{first_connection}")


@scenario(writes=True)
def run_cancel(paflow):
    """`{run}` must be a run of the flow without a row that is going. It is cancelled afterwards."""
    run = ("{default_env}", "service:{bare_flow}", "{run}")
    paflow("run", "cancel", *run, "--dry-run")
    paflow("run", "cancel", *run, "--yes", expect=3)
    paflow("run", "cancel", *run, "--yes", "--expect-digest", "{digest}")
    paflow("run", "get", *run)
    paflow("run", "cancel", *run, "--yes")


@scenario(writes=True)
def admin_delete(paflow):
    """Needs a sign-in at admin-write. Both flows must be off, and made to be deleted. Both are gone afterwards."""
    for flow, more in ((("{env}", "workflow:{flow}"), ()),
                       (("{default_env}", "service:{bare_flow}"), ("--accept-unconditional",))):
        paflow("admin", "flow", "delete", *flow, "--dry-run")
        paflow("admin", "flow", "delete", *flow, "--yes", expect=3)
        paflow("admin", "flow", "delete", *flow, "--yes", "--expect-digest", "{digest}", *more)
        paflow("admin", "flow", "get", *flow, expect=1)


@scenario(writes=True)
def admin_restore(paflow):
    """Needs a sign-in at admin-write. The flow without a row must be off. It is deleted and brought back, and off afterwards."""
    flow = ("{default_env}", "service:{bare_flow}")
    paflow("admin", "flow", "delete", *flow, "--dry-run")
    paflow("admin", "flow", "delete", *flow, "--yes", "--expect-digest", "{digest}", "--accept-unconditional")
    paflow("admin", "flow", "restore", *flow, "--dry-run")
    paflow("admin", "flow", "restore", *flow, expect=3)
    paflow("admin", "flow", "restore", *flow, "--yes")
    paflow("admin", "flow", "restore", *flow, "--yes")


@scenario(writes=True)
def flow_delete(paflow):
    """Both flows must be off, and made to be deleted. Both are gone afterwards."""
    for flow, more in ((("{env}", "workflow:{flow}"), ()),
                       (("{default_env}", "service:{bare_flow}"), ("--accept-unconditional",))):
        paflow("flow", "delete", *flow, "--dry-run")
        paflow("flow", "delete", *flow, expect=3)
        paflow("flow", "delete", *flow, "--yes", expect=3)
        paflow("flow", "delete", *flow, "--yes", "--expect-digest", "{digest}", *more)
        paflow("flow", "get", *flow, expect=1)


@scenario(writes=False, application=True)
def application(paflow):
    """What an application user with a role that reads can see, by its organisation alone."""
    paflow("flow", "list", "{org}")
    paflow("flow", "get", "{org}", "workflow:{flow}")
    paflow("flow", "get", "{org}", "workflow:{unknown}", expect=1)
    paflow("flow", "owners", "{org}", "workflow:{bound_flow}")
    paflow("flow", "connections", "{org}", "workflow:{bound_flow}")
    paflow("run", "list", "{org}", "workflow:{run_flow}", "--source", "dataverse", expect=4)
    paflow("solution", "list", "{org}")
    paflow("solution", "flows", "{org}", "{solution}")
    paflow("connref", "list", "{org}")
    paflow("envvar", "list", "{org}")
    paflow("doctor", "--env", "{org}")
