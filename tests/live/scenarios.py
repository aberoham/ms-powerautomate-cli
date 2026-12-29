"""The scenarios. To add one, write a function here and say with `scenario` whether it writes.

A step is a whole `paflow` command, and the exit code that it should have. `run.py` fills in `{env}`, `{env_name}`,
`{flow}`, `{flow_name}`, `{default_env}`, `{bare_flow}` and `{unknown}`, an id that nothing has: no value of a tenant is in this file. A command or an answer that is
new here needs its fields in `tables.py` too.
"""

ALL = {}


def scenario(writes):
    def add(function):
        function.writes = writes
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


@scenario(writes=True)
def flow_disable(paflow):
    """Both flows must be on, and both are off afterwards."""
    for flow in (("{env}", "workflow:{flow}"), ("{default_env}", "service:{bare_flow}")):
        paflow("flow", "disable", *flow, "--dry-run")
        paflow("flow", "disable", *flow, expect=3)
        paflow("flow", "disable", *flow, "--yes")
        paflow("flow", "disable", *flow, "--yes")
