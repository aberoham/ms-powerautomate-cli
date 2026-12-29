#!/usr/bin/env python3
"""Shows where the services now answer in another form than in `tests/recordings`.

    python3 tests/live/run.py --as now && python3 tests/live/drift.py [--from now] [--show] [SCENARIO ...]

It reads the new capture as it is, because one with a new field cannot be cleaned. It compares how each command
ended, and for each request the route, the status, the error code, and the names and types of the fields. It prints no values. A
name that `tables.py` does not have is shown only with `--show`. Exits 1 when something differs. Some fields come
and go with what is in the tenant, so read the list before you believe it.
"""

import argparse
import json
import sys
import urllib.parse

import clean
import tables

TYPES = {dict: "object", list: "list", str: "text", bool: "yes/no", int: "number", float: "number", type(None): "null"}


def fields(table, value, show, at=""):
    """Each field with its type, as `value[].id: text`."""
    if isinstance(table, tables.Nested) and isinstance(value, str):
        try:
            value, table, at = json.loads(value), table.table, f"{at}(JSON)"
        except ValueError:
            pass
    if table == "left out":
        return
    if table == "inputs" and isinstance(value, dict):
        table = tables.API_INPUTS
    yield f"{at or 'the answer'}: {TYPES[type(value)]}"
    if isinstance(value, dict):
        known = table if isinstance(table, dict) else {}
        for name, item in value.items():
            if name in known and name != "*":
                yield from fields(known[name], item, show, f"{at}.{name}" if at else name)
            elif "*" in known:
                yield from fields(known["*"], item, show, f"{at}.*")
            else:
                yield f"{at}.{name if show else '(a name that no table has)'}: {TYPES[type(item)]}"
    elif isinstance(value, list):
        for item in value:
            yield from fields(table[0] if isinstance(table, list) and table else None, item, show, f"{at}[]")
    elif isinstance(table, (set, frozenset)) and value is not None and value not in table:
        yield f"{at}: {repr(value) if show else 'a word that no table has'}"


def public(table, name, value):
    """The value where the table holds it, so that it is the tool's own word. Others can be the tenant's."""
    words = table.get(name)
    known = isinstance(words, (set, frozenset)) and value in words
    return f"{name if words else '(unknown)'}={value if known else '...'}"


def asked(exchange):
    """A request without the tenant's values."""
    path, _, query = exchange["target"].partition("?")
    route = clean.route_of(exchange["host"], urllib.parse.unquote(path))
    pairs = [map(urllib.parse.unquote, pair.partition("=")[::2]) for pair in query.split("&") if pair]
    names = [public(tables.QUERY, name, value) for name, value in pairs]
    sent = [public(tables.REQUEST_HEADERS, *header) for header in sorted(exchange["requestHeaders"].items())]
    where = f"{route.service} {route.path}" if route else "a route that no table has"
    return (f"{exchange['method']} {where}{'?' if names else ''}{'&'.join(names)} [{', '.join(sent)}]: "
            f"HTTP {exchange['status']}"), route


def shape(exchange, body, show):
    route = asked(exchange)[1]
    if body is None:
        return {"no body"}
    if exchange["status"] < 400:
        return set(fields(route.answer if route else None, body, show))
    error = body.get("error", body) if isinstance(body, dict) else None
    code = error.get("code") if isinstance(error, dict) else None
    told = code if isinstance(code, str) and code in tables.CODES else "none" if code is None else "one that no table has"
    return {*fields(tables.ERROR, body, show), f"error code: {told}"}


def answered(exchanges):
    """Without the requests that were sent again because a server was busy or failed."""
    return [one for one, after in zip(exchanges, [*exchanges[1:], None])
            if not (after and one["status"] in (401, 429, 502, 503, 504) and one["target"] == after["target"])]


def differences(recorded, now, show=False):
    """`recorded` is a file of tests/recordings, and `now` the steps of a raw capture."""
    old = [(step, [(one, one.get("response")) for one in answered(step["exchanges"])]) for step in recorded["steps"]]
    # `notJson` stands for a body without its content.
    new = [(step, [(one, (one["response"] or {}).get("json", one["response"])) for one in answered(exchanges)])
           for step, exchanges in now]
    if [step["args"] for step, _ in old] != [step["args"] for step, _ in new]:
        yield "other commands: record this scenario again"
        return
    for number, ((before, was), (after, are)) in enumerate(zip(old, new), 1):
        at = f"step {number}, paflow {' '.join(before['args'])}"
        if before["exit"] != after["exit"]:
            yield f"{at}: exit {before['exit']} became {after['exit']}"
        sent, sends = [asked(one)[0] for one, _ in was], [asked(one)[0] for one, _ in are]
        if sent != sends:
            yield f"{at}: other requests or statuses"
            yield from (f"  - {line}" for line in sent)
            yield from (f"  + {line}" for line in sends)
            continue
        for line, (one, body), (other, other_body) in zip(sent, was, are):
            forms = shape(one, body, show), shape(other, other_body, show)
            for sign, only in (("-", forms[0] - forms[1]), ("+", forms[1] - forms[0])):
                yield from (f"{at}: {line}\n    {sign} {field}" for field in sorted(only))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--from", dest="run", default="now", metavar="NAME", help="the run to read: target/live/NAME")
    parser.add_argument("--show", action="store_true", help="also print unknown names and words, which can be private")
    parser.add_argument("scenarios", nargs="*")
    options = parser.parse_args()
    found = False
    for name, folder in clean.captures(options.run, options.scenarios).items():
        path = clean.RECORDINGS / f"{name}.json"
        if not path.exists():
            print(f"{name}: not in tests/recordings")
            found = True
            continue
        told, steps = clean.capture(folder)
        lines = [] if told["good"] else ["the run did not end as expected"]
        lines += differences(json.loads(path.read_text(encoding="utf-8")), steps, options.show)
        print(f"{name}: {'another form' if lines else 'as recorded'}")
        print("".join(f"  {line}\n" for line in lines), end="")
        found |= bool(lines)
    sys.exit(found)


if __name__ == "__main__":
    main()
