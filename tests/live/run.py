#!/usr/bin/env python3
"""Runs the scenarios with a real `paflow` against the tenant made for tests, and records what the services answer.

    python3 tests/live/run.py [--paflow PATH] [--as NAME] [SCENARIO ...]

`docs/live-tests.md` says what it needs. Each scenario becomes a folder below target/live/NAME: `steps.json`, and one
file for each exchange. Those files hold the tenant's data. `clean.py` makes the public form.
A scenario that writes runs only when it is named, and so does one that an application runs.
"""

import argparse
import datetime
import json
import os
import re
import shutil
import socket
import subprocess
import sys
import time
from pathlib import Path

import addon
import scenarios
import tables
import tenant
from clean import CHANGED_DEFINITION, LIVE, ROOT, SAVED_CONTENT, SAVED_DEFINITION, UNKNOWN


class Run:
    """What a scenario uses: `paflow("env", "list")` runs a command and gives its parsed output."""

    def __init__(self, program, raw, env, settings, writes=False):
        self.writes = writes
        self.undoing = False
        self.service_id = settings.flow_service_id
        self.program, self.raw, self.env = program, raw, env
        self.fill = {"{env}": settings.env_id, "{env_name}": settings.env_name, "{unknown}": UNKNOWN,
                     "{flow}": settings.flow_id, "{flow_name}": settings.flow_name, "{person}": settings.user_id, "{solution}": settings.solution_name,
                     "{default_env}": f"Default-{settings.tenant_id}", "{bare_flow}": settings.bare_flow_id,
                     "{run_flow}": settings.run_flow_id, "{run}": settings.run_id, "{bound_flow}": settings.bound_flow_id, "{org}": f"org:{settings.org_host}",
                     "{out}": str(raw / SAVED_CONTENT), "{saved}": str(raw / SAVED_DEFINITION), "{changed}": str(raw / CHANGED_DEFINITION),
                     "{variable}": settings.variable_name, "{reference}": settings.reference_name,
                     "{first_connection}": settings.first_connection, "{second_connection}": settings.second_connection}
        self.variable, self.reference = settings.variable_id, settings.reference_id
        for name, text in zip(("first", "second"), tables.VALUE_TEXTS):
            file = raw / f"{name}.txt"
            file.write_text(text, encoding="utf-8")
            self.fill[f"{{{name}}}"] = str(file)
        self.steps, self.good = [], True
        # The commands whose plan was seen to be about a flow made for tests.
        self.checked = set()
        # Of the last plan that `--dry-run` showed.
        self.digest = self.version = ""
        # Whether the proxy let a change of this run through.
        self.sent = False

    def filled(self, arg):
        """A placeholder can stand after a word, as in `service:{flow}`."""
        for name, value in {**self.fill, "{digest}": self.digest}.items():
            arg = arg.replace(name, value)
        return arg

    def __call__(self, *args, expect=0, shows=None):
        """`shows` is what some fields of the results have to be, or a function that says whether they are right."""
        number = len(self.steps) + 1
        (self.raw / "step").write_text(f"{number:03}")
        (self.raw / addon.PERMIT).unlink(missing_ok=True)
        (self.raw / SAVED_CONTENT).unlink(missing_ok=True)
        (self.raw / addon.CONTENT).unlink(missing_ok=True)
        if "{changed}" in args and not (self.raw / CHANGED_DEFINITION).exists():
            (self.raw / CHANGED_DEFINITION).write_text(another_text((self.raw / SAVED_DEFINITION).read_text(encoding="utf-8")), encoding="utf-8")
        # A run is named after its flow, and a definition after the file.
        named = args[:2] in (("flow", "update"), ("envvar", "set"), ("connref", "bind")) or args[2:3] in (("add-co-owner",), ("remove-co-owner",))
        whole = args[:6 + (args[0] == "admin") if named else 4 + (args[0] == "admin" or args[:2] == ("run", "cancel"))]
        command, reference = changed(args)
        if self.writes and "--yes" in args and expect == 0 and whole in self.checked:
            # A co-owner is a matter of the flow service, also for a flow with a row.
            surface = "flow-service" if command.endswith("co-owner") else "dataverse" if command in ("set", "bind") else SURFACES[reference.partition(":")[0]]
            # A row is changed by the same request, whoever asks.
            admin = "admin " if args[0] == "admin" and surface == "flow-service" else ""
            if command == "update":
                # The proxy lets through what is in this file, and nothing else.
                content = json.loads(Path(self.filled(whole[-1])).read_text(encoding="utf-8"))["content"]
                (self.raw / addon.CONTENT).write_text(json.dumps(content))
            wanted = self.filled(whole[-1]) if command in ("set", "bind") else ""
            if command == "set":
                wanted = Path(wanted).read_text(encoding="utf-8")
            (self.raw / addon.PERMIT).write_text(addon.permit_text(admin + command, surface, self.version, wanted))
            # One plan, one change: the same command again gets no second one.
            self.checked.discard(whole)
        args = [*args, "--json"]
        approved = (self.raw / addon.PERMIT).exists()
        try:
            done = subprocess.run([self.program, *map(self.filled, args)], env=self.env,
                                  capture_output=True, text=True, encoding="utf-8", timeout=400)
        except subprocess.TimeoutExpired:
            done = subprocess.CompletedProcess(args, None, "", "it took too long")
        # The proxy takes the permit away with the change that it lets through.
        self.sent |= approved and not (self.raw / addon.PERMIT).exists()
        try:
            shown = json.loads(done.stdout) if done.stdout.strip() else None
        except ValueError:
            shown = "not JSON"
        count = len(list(self.raw.glob(f"{number:03}-*.json")))
        self.steps.append({"args": args, "exit": done.returncode, "stdout": shown, "stderr": done.stderr.strip(),
                           "exchanges": count})
        good = done.returncode == expect and shown != "not JSON" and count > 0
        if good and shows:
            results = (shown or {}).get("results") or {}
            # As text, since `False == 0` here.
            good = all(name in results and (value(results[name]) if callable(value) else json.dumps(results[name]) == json.dumps(value))
                       for name, value in shows.items())
        self.good &= good
        # The output holds the tenant's data, so it is not printed.
        print(f"  {'ok ' if good else 'BAD'} exit {done.returncode}, {count} exchanges: paflow {' '.join(args)}")
        if self.writes and not good:
            # What was to be true before the next change is not.
            raise Stopped
        # A plan that has nothing to do is none.
        results = (shown or {}).get("results") or {}
        if self.undoing and "--dry-run" in args and expect == 0 and results.get("write") == "not_needed" and "plan" not in results:
            raise AsItWas
        if self.writes and "--dry-run" in args and expect == 0:
            if command == "set":
                self.made_for_tests(shown, self.variable, "variable", "paflow_")
                self.one_of_the_two_texts(number)
            elif command == "bind":
                self.made_for_tests(shown, self.reference, "reference", "paflow_")
                self.one_of_the_two_connections(shown["results"]["plan"]["target"])
            else:
                self.made_for_tests(shown, self.filled(reference).partition(":")[2])
            if command.endswith("-co-owner"):
                self.one_flow_in_both_services(number)
            if command == "update":
                self.one_place_while_off(shown["results"]["plan"])
            self.checked.add(whole)
            self.digest = shown["results"]["plan"]["digest"]
            self.version = shown["results"]["plan"].get("if_match") or ""
        return shown

    def made_for_tests(self, shown, wanted, what="flow", prefix="paflow-"):
        """Stops unless a plan names this very flow or variable, and it is one that this project made."""
        target = (shown or {}).get("results", {}).get("plan", {}).get("target", {})
        named = str(target.get(what, "")).lower() == wanted.lower() != ""
        if not named or not target.get("name", "").startswith(prefix):
            print(f"  BAD the {what} was not made for tests")
            self.good = False
            raise Stopped

    def one_flow_in_both_services(self, number):
        """Stops unless the flow service said in this step that the two ids of the variables are of one flow. The proxy lets the second one through."""
        path = f"/scopes/admin/environments/{self.fill['{env}']}/flows/{self.fill['{flow}']}"
        said = []
        for file in self.raw.glob(f"{number:03}-*.json"):
            exchange = json.loads(file.read_text())
            of_flow = exchange.get("target", "").partition("?")[0].lower().endswith(path.lower())
            if (exchange.get("method"), exchange.get("host"), of_flow) != ("GET", addon.clean.tables.HOSTS["flow-service"], True):
                continue
            record = (exchange.get("response") or {}).get("json")
            inner = record.get("properties") if isinstance(record, dict) else None
            ids = (record.get("name"), inner.get("workflowEntityId")) if isinstance(inner, dict) and exchange.get("status") == 200 else ()
            said.append(tuple(str(one).lower() for one in ids))
        if said and set(said) == {(self.service_id, self.fill["{flow}"])}:
            return
        print("  BAD the two ids of the flow are not of one flow")
        self.good = False
        raise Stopped

    def one_of_the_two_texts(self, number):
        """Stops when the variable held anything but a text of this project in this step: somebody else changed it since."""
        held = []
        for file in self.raw.glob(f"{number:03}-*.json"):
            exchange = json.loads(file.read_text())
            if exchange.get("target", "").partition("?")[0].endswith("/environmentvariablevalues"):
                record = (exchange.get("response") or {}).get("json")
                rows = record.get("value") if isinstance(record, dict) else None
                held += [row.get("value") for row in rows] if rows else [None]
        if held and all(text in tables.VALUE_TEXTS for text in held):
            return
        print("  BAD the variable has another value, so somebody else changed it")
        self.good = False
        raise Stopped

    def one_of_the_two_connections(self, target):
        """Stops when the reference was bound to anything else: somebody else changed it since."""
        if target.get("bound to") not in (self.fill["{first_connection}"], self.fill["{second_connection}"]):
            print("  BAD the reference is bound to another connection, so somebody else changed it")
            self.good = False
            raise Stopped

    def one_place_while_off(self, plan):
        """Stops when the flow is on, or when it differs from the file in more than the one text: somebody else changed it."""
        off = plan["target"].get("state") == "off" and plan["target"].get("applies") == "once the flow is turned on"
        if not off or not plan["effects"][0].endswith(" It differs in 1 place:"):
            print("  BAD the flow is on, or somebody else changed it")
            self.good = False
            raise Stopped


def another_text(saved):
    """A saved definition with `CHANGED_TEXT` in its one `Compose` action."""
    envelope = json.loads(saved)
    # The flow service has it one level higher.
    actions = envelope["content"].get("properties", envelope["content"])["definition"]["actions"].values()
    texts = [action for action in actions if action["type"] == "Compose" and isinstance(action["inputs"], str)]
    if len(texts) != 1 or texts[0]["inputs"].casefold() == tables.CHANGED_TEXT.casefold():
        print("  BAD the flow does not have one Compose action with a text of its own")
        raise Stopped
    texts[0]["inputs"] = tables.CHANGED_TEXT
    return json.dumps(envelope, indent=1)


# Where the flow of a reference is changed, and so which of the two flows of the variables it is.
SURFACES = {"workflow": "dataverse", "service": "flow-service"}


def changed(args):
    """The word after `flow`, and the flow."""
    words = args[1:] if args[0] == "admin" else args
    return (words[1], words[3]) if len(words) > 3 else ("", "")


def put_back(scenario, run):
    """After a stop in the middle. It goes through the same plan and the same permit as the change did, so it changes nothing that
    somebody else has changed since."""
    if not run.sent:
        return
    run.undoing = True
    try:
        try:
            scenario.undo(run)
        except AsItWas:
            pass
        print("  what the scenario changed is as it was")
    except Stopped:
        print(f"  BAD look at what the scenario changed: it may not be as it was. What a flow had is in {run.fill['{saved}']}")


class AsItWas(Exception):
    """There is nothing to put back."""


class Stopped(Exception):
    """A scenario that writes goes no further."""


def signed_in(program, env, settings, application):
    """Stops unless `paflow` is signed in as the settings say. This command sends nothing."""
    done = subprocess.run([program, "auth", "status", "--json"], env=env, capture_output=True, text=True, timeout=120)
    try:
        found = json.loads(done.stdout)["results"]
    except (ValueError, KeyError):
        sys.exit("paflow auth status failed, so nothing was run. Is the account signed in?")
    who = ((("client_id", settings.application_id), ("user_id", "none"), ("account", settings.application_id)) if application else
           (("client_id", settings.client_id), ("user_id", settings.user_id), ("account", settings.account)))
    for name, expected in (("tenant_id", settings.tenant_id), *who):
        if str(found[name]).lower() != expected.lower():
            sys.exit(f"the {name} of the sign-in is not the one in the variables, so nothing was run")
    # Recordings are played back with all that there are.
    for name in ("dataverse",) if application else ("flow-service", "power-platform-api", "dataverse"):
        if found["resources"].get(name, {}).get("state") != "have":
            sys.exit(f"the sign-in does not have {name}, so nothing was run")


def environment(port, certificate, account):
    """The variables for `paflow`: no setting of this shell but where its sign-in is, and every request by the proxy."""
    kept = {"PAFLOW_CONFIG_DIR", "PAFLOW_TOKEN_STORE"}
    env = {name: value for name, value in os.environ.items()
           if (not name.startswith("PAFLOW_") or name in kept) and not name.lower().endswith("_proxy")}
    return {**env, "HTTPS_PROXY": f"http://127.0.0.1:{port}", "NO_PROXY": "", "PAFLOW_CA_BUNDLE": str(certificate),
            "PAFLOW_ACCOUNT": account, "PAFLOW_NO_INPUT": "true"}


def finished(raw):
    """Whether a run went well to its end."""
    try:
        return json.loads((raw / "steps.json").read_text())["good"] is True
    except (OSError, ValueError, KeyError):
        return False


def record(name, scenario, program, folder, settings):
    raw = folder / name
    if (raw / SAVED_DEFINITION).exists() and not finished(raw):
        # It may be the only copy of what the flow had.
        sys.exit(f"the last run of {name} did not end well. Look at the flow, and then move {raw / SAVED_DEFINITION} away")
    shutil.rmtree(raw, ignore_errors=True)
    raw.mkdir(parents=True)
    (raw / "step").write_text("000")
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        port = probe.getsockname()[1]
    account = settings.application_id if scenario.application else settings.account
    conf = LIVE / ".proxy"
    certificate = conf / "mitmproxy-ca-cert.pem"
    proxy = subprocess.Popen(
        ["mitmdump", "-q", "--listen-host", "127.0.0.1", "--listen-port", str(port), "--set", f"confdir={conf}",
         # Any other connection, so each one to the identity platform, stays closed to the proxy.
         "--allow-hosts", f"^{addon.SERVICES}:443$", "-s", str(ROOT / "tests/live/addon.py")],
        env={**os.environ, "PAFLOW_LIVE_RAW": str(raw), "PAFLOW_LIVE_MAY_WRITE": "yes" if scenario.writes else "no"})
    try:
        for _ in range(100):
            if proxy.poll() is not None:
                sys.exit("the proxy stopped, so nothing was run")
            with socket.socket() as probe:
                if certificate.exists() and (raw / "ready").exists() and probe.connect_ex(("127.0.0.1", port)) == 0:
                    break
            time.sleep(0.2)
        else:
            sys.exit("the proxy did not start, so nothing was run")
        run = Run(program, raw, environment(port, certificate, account), settings, scenario.writes)
        signed_in(program, run.env, settings, scenario.application)
        print(f"{name} ({'WRITES' if scenario.writes else 'reads'})")
        try:
            scenario(run)
        except Stopped:
            print("  stopped here")
            if scenario.undo:
                put_back(scenario, run)
            # Whatever stopped it, a part of a scenario is no recording.
            run.good = False
    finally:
        proxy.terminate()
        proxy.wait()
    if (raw / "refused").exists():
        print(f"  BAD the proxy refused {(raw / 'refused').read_text().strip()}")
        # What was printed can hold what the proxy kept from the disk.
        run.good, run.steps = False, []
    (raw / "steps.json").write_text(json.dumps(
        {"recorded": str(datetime.date.today()), "good": run.good, "steps": run.steps}, indent=1))
    return run.good


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--paflow", default=str(ROOT / "target/release/paflow"), help="the program, instead of target/release/paflow")
    parser.add_argument("--as", dest="run", default="recorded", metavar="NAME", help="where to: target/live/NAME")
    parser.add_argument("scenarios", nargs="*")
    options = parser.parse_args()
    if unknown := set(options.scenarios) - set(scenarios.ALL):
        sys.exit(f"no such scenario: {', '.join(sorted(unknown))}")
    if not re.fullmatch(r"[a-z0-9]+", options.run):
        sys.exit("the name of a run is small letters and digits")
    program = shutil.which(options.paflow)
    if not program or not shutil.which("mitmdump"):
        sys.exit("needs mitmdump, and a paflow: cargo build --release")
    settings = tenant.read()
    # Only this person can read what is written from here on.
    os.umask(0o077)
    LIVE.mkdir(parents=True, exist_ok=True)
    names = options.scenarios or [name for name, scenario in scenarios.ALL.items() if not (scenario.writes or scenario.application)]
    failed = [name for name in names
              if not record(name, scenarios.ALL[name], program, LIVE / options.run, settings)]
    if failed:
        sys.exit(f"not as expected: {', '.join(failed)}. What was printed is in steps.json, with the tenant's data")


if __name__ == "__main__":
    main()
