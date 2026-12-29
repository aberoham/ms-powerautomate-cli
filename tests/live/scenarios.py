"""The scenarios. To add one, write a function here and say with `scenario` whether it writes.

A step is a whole `paflow` command, and the exit code that it should have. `run.py` fills in `{env}`, `{env_name}`,
`{flow}`, `{flow_name}` and `{unknown}`, an id that nothing has: no value of a tenant is in this file. A command or an answer that is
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
