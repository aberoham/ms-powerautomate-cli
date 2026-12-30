"""Tests of the scripts on planted values, without a tenant: python3 -m unittest discover -s tests/live

The planted values stand for a tenant's. They are put together here, so that this file passes the public-data lint.
"""

import base64
import contextlib
import copy
import io
import json
import os
import sys
import tempfile
import types
import unittest
import urllib.parse
import uuid
from pathlib import Path
from unittest import mock

sys.dont_write_bytecode = True

import addon
import clean
import drift
import run
import scenarios
import tables
import tenant


def planted(name):
    return str(uuid.uuid5(uuid.NAMESPACE_DNS, name))


NAME = "fabrikam"
HOST = NAME + "prod" + ".crm4." + "dynamics.com"
OTHER_HOST = "northwind" + ".crm4." + "dynamics.com"
DOMAIN = NAME + "tests." + "onmicrosoft.com"
VARIABLES = {
    "TENANT_ID": planted("tenant"), "CLIENT_ID": planted("client"), "USER_ID": planted("user"), "ENV_ID": planted("env"),
    "ORG_ID": planted("org"), "APPLICATION_ID": planted("application"), "ORG_HOST": HOST, "ENV_NAME": "Quarterly Zebra", "ACCOUNT": "dana.quill" + "@" + DOMAIN,
    "FLOW_ID": planted("flow"), "FLOW_SERVICE_ID": planted("flow in its service"), "FLOW_NAME": "paflow-planted", "SOLUTION_NAME": "paflow-parts", "BARE_FLOW_ID": planted("bare flow"),
    "RUN_FLOW_ID": planted("run flow"), "BOUND_FLOW_ID": planted("bound flow"), "VARIABLE_NAME": "paflow_planted", "VARIABLE_ID": planted("variable"),
    "VARIABLE_VALUE_ID": planted("value of it"), "REFERENCE_NAME": "paflow_bound", "REFERENCE_ID": planted("reference"),
    "FIRST_CONNECTION": planted("first").replace("-", "").lower(), "SECOND_CONNECTION": planted("second").replace("-", "").lower(), "RUN_ID": "08584" + "7" * 24 + "CU09",
    "PRIVATE": "Dana; Quill; Fabrikam Zürich",
}
SETTINGS = tenant.read({f"PAFLOW_LIVE_{name}": value for name, value in VARIABLES.items()})
STRANGER = planted("somebody else")
# What the flow service says of the flow with a row.
ONE_FLOW = {
    "method": "GET", "host": "api.flow.microsoft.com", "status": 200,
    "target": f"/providers/Microsoft.ProcessSimple/scopes/admin/environments/{SETTINGS.env_id}/flows/{SETTINGS.flow_id}?api-version=2016-11-01",
    "response": {"json": {"name": SETTINGS.flow_service_id, "properties": {"workflowEntityId": SETTINGS.flow_id}}}}
LIST = "/environmentmanagement/environments"
QUERY = "?api-version=2022-03-01-preview"
# As Dataverse and the flow service write them: a cookie with ids in it, encoded twice.
COOKIE = f'<cookie pagenumber="2" istracking="False" last="{{{SETTINGS.env_id.upper()}}}" name="{SETTINGS.env_name}" />'
TOKEN = base64.b64encode(urllib.parse.quote(COOKIE).encode()).decode()
PLATFORM, FLOW = "api.powerplatform.com", "api.flow.microsoft.com"

RECORD = {
    "id": SETTINGS.env_id, "displayName": SETTINGS.env_name, "tenantId": SETTINGS.tenant_id, "type": "Developer",
    "geo": "switzerland", "state": "Enabled", "createdDateTime": "2026-11-03T14:15:16.1234567Z",
    "url": f"https://{HOST}", "domainName": NAME + "prod", "dataverseId": SETTINGS.org_id.upper(),
    "createdBy": {"id": STRANGER, "displayName": "Morgan Yew", "userPrincipalName": "morgan.yew" + "@" + DOMAIN},
}
DEFAULT = {"id": f"Default-{SETTINGS.tenant_id}", "type": "Default", "geo": "switzerland", "state": "Disabled"}
OTHER = {"id": planted("other env"), "displayName": "Payroll", "type": "Sandbox", "url": f"https://{OTHER_HOST}/"}


def exchange(target, answer, status=200, host=PLATFORM, **more):
    return {
        "method": "GET", "host": host, "target": target, "requestHeaders": {"accept": "application/json"},
        "otherRequestHeaders": ["host", "user-agent", "x-ms-client-request-id"], "request": None, "status": status,
        "headers": {"content-type": "application/json; charset=utf-8", "x-ms-request-id": planted(target)},
        "otherHeaders": ["date", "x-ms-something-new"], "response": answer and {"json": answer}, **more}


def step(args, exchanges, results, code=0):
    printed = {"results": results, "count": 1} if code == 0 else {"error": results}
    return {"args": [*args, "--json"], "exit": code, "stdout": printed, "stderr": "", "exchanges": len(exchanges)}, exchanges


def listed(record):
    return {"id": record["id"], "name": record.get("displayName"), "type": record["type"], "region": record.get("geo")}


def good():
    """The steps of a run that has everything the services are known to send."""
    first, second = f"{LIST}{QUERY}", f"{LIST}{QUERY}&%24skiptoken={urllib.parse.quote(TOKEN, safe='')}"
    refused = {"error": {"code": "EnvironmentAccessDenied", "message": f"Dana Quill may not open {STRANGER}"}}
    evidence = f"{SETTINGS.env_name}, from power-platform-api"
    # A copy, because the tests change it.
    return copy.deepcopy([
        step(["env", "list"], [
            exchange(first, {"value": [DEFAULT, RECORD], "nextLink": f"https://{PLATFORM}{second}"}),
            exchange(second, {"value": [OTHER]})], [listed(DEFAULT), listed(RECORD), listed(OTHER)]),
        step(["env", "get", "{unknown}"], [
            exchange(f"/providers/Microsoft.ProcessSimple/environments/{clean.UNKNOWN}?api-version=2016-11-01", refused, 403, FLOW)],
            {"code": "AccessDenied", "status": 403, "message": f"{FLOW} answered HTTP 403",
             "request_ids": {"x-ms-request-id": planted("a request")}}, 1),
        step(["doctor", "--env", "{env}"], [
            exchange(f"{LIST}/{SETTINGS.env_id}{QUERY}", RECORD),
            exchange("/api/data/v9.2/WhoAmI", {
                "@odata.context": f"https://{HOST}/api/data/v9.2/$metadata#Microsoft.Dynamics.CRM.WhoAmIResponse",
                "BusinessUnitId": planted("unit"), "UserId": planted("system user"), "OrganizationId": SETTINGS.org_id},
                host=HOST)],
            [{"section": "Environment", "check": "record", "status": "have", "evidence": evidence},
             {"section": "Dataverse", "check": "database", "status": "have", "evidence": HOST}]),
    ])


class Folder(unittest.TestCase):
    """Raw captures in a folder that is removed afterwards."""

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)

    def capture(self, steps, good=True, name="planted"):
        raw = self.folder / "recorded" / name
        raw.mkdir(parents=True, exist_ok=True)
        for number, (_, exchanges) in enumerate(steps, 1):
            for count, one in enumerate(exchanges, 1):
                (raw / f"{number:03}-{count:05}.json").write_text(json.dumps(one))
        told = {"recorded": "2026-12-29", "good": good, "steps": [one for one, _ in steps]}
        (raw / "steps.json").write_text(json.dumps(told))
        return raw

    def cleaned(self, steps):
        return clean.clean(self.capture(steps), SETTINGS)


class Cleaning(Folder):
    def test_everything_planted_is_replaced(self):
        document, problems = self.cleaned(good())
        self.assertEqual([], [(str(problem), problem.shown) for problem in problems])
        text = json.dumps(document, ensure_ascii=False).casefold()
        for value in [*SETTINGS.words(), STRANGER, TOKEN, "morgan", "payroll", "northwind", "switzerland", "14:15:16",
                      planted("a request"), planted("unit"), planted("other env"), "zebra", "quill"]:
            self.assertNotIn(value.casefold(), text)
            self.assertNotIn(urllib.parse.quote(value, safe="").casefold(), text)

    def test_a_value_has_the_same_stand_in_everywhere(self):
        document, _ = self.cleaned(good())
        listing, refusal, doctor = document["steps"]
        first, second = listing["exchanges"]
        # The request for the next page is still the link of the page before.
        self.assertEqual(first["response"]["nextLink"], f"https://{PLATFORM}{second['target']}")
        self.assertTrue(second["target"].endswith("&$skiptoken=made-up-token-1"))
        default, record = first["response"]["value"]
        self.assertEqual(default["id"], f"Default-{clean.MADE_UP}02")
        self.assertEqual((record["id"], record["displayName"]), (clean.MADE_UP + "31", "Contoso Dev"))
        self.assertEqual(record["url"], "https://contoso.crm.dynamics.com")
        self.assertEqual(second["response"]["value"][0]["url"], "https://contoso.crm4.dynamics.com/")
        self.assertEqual(listing["stdout"]["results"][1]["name"], "Contoso Dev")
        self.assertIn(clean.UNKNOWN, refusal["exchanges"][0]["target"])
        self.assertEqual(doctor["stdout"]["results"][0]["evidence"], "Contoso Dev, from power-platform-api")
        self.assertEqual(doctor["stdout"]["results"][1]["evidence"], "contoso.crm.dynamics.com")

    def stopped(self, change, *parts):
        """`change` spoils the first step. The place is told, and the planted word is not."""
        steps = good()
        change(steps[0])
        _, problems = self.cleaned(steps)
        told = "\n".join(map(str, problems))
        self.assertTrue(problems)
        self.assertNotIn("canary", told.casefold())
        for part in parts:
            self.assertIn(part, told)

    def test_what_no_table_has_stops_it(self):
        def answer(one):
            return one[1][0]["response"]["json"]

        self.stopped(lambda one: answer(one)["value"][1].update(canaryField=1),
                     "step 1, exchange 1 answer.value[1]: field 12 of 12")
        self.stopped(lambda one: answer(one)["value"][1]["createdBy"].update(canary="x"), ".createdBy: field 4")
        self.stopped(lambda one: answer(one)["value"][1].update(state="Canary"), ".state: a word")
        self.stopped(lambda one: answer(one)["value"][1].update(id="canary-7"), ".id: not an id")
        self.stopped(lambda one: answer(one)["value"][1].update(displayName={"canary": 1}), ".displayName: not text")
        self.stopped(lambda one: answer(one)["value"][1].update(createdDateTime="canary"), ".createdDateTime: not a time")
        self.stopped(lambda one: answer(one).update(nextLink="https://canary.example/x"), ".nextLink: a host")
        self.stopped(lambda one: answer(one).update(nextLink=f"https://{PLATFORM}{LIST}?canary=1"), "query parameter 1")
        self.stopped(lambda one: one[1][0].update(host="canary.crm.evil.example"), "exchange 1 host: a host")
        self.stopped(lambda one: one[1][0].update(target="/canary"), "exchange 1 address: a path")
        self.stopped(lambda one: one[1][0].update(method="POST"), "not in CHANGES")
        self.stopped(lambda one: one[1][0].update(request={"json": {"canary": 1}}), "another body")
        self.stopped(lambda one: one[1][0].update(otherHeaders=["canary"]), "a header")
        self.stopped(lambda one: one[1][0]["headers"].update({"canary": "x"}), "headers: field 2")
        self.stopped(lambda one: one[1][0].update(response={"notJson": 7}), "not JSON")
        self.stopped(lambda one: one[0]["stdout"].update(canary=1), "output: field")
        self.stopped(lambda one: one[0].update(stderr="warning: Canary"), "standard error: a word")
        self.stopped(lambda one: one[0].update(args=["canary"]), "output: the output of a command")

    def test_nothing_is_written_when_it_stops(self):
        steps = good()
        steps[0][1][0]["response"]["json"]["value"][0]["type"] = "CanaryType"
        self.capture(steps)
        self.capture(good(), name="whole")
        self.capture(good(), good=False, name="failed")
        out = self.folder / "out"
        out.mkdir()
        shown = []
        for flags in ([], ["--show"]):
            said = io.StringIO()
            with mock.patch.multiple(clean, LIVE=self.folder, RECORDINGS=out), contextlib.redirect_stdout(said), \
                    mock.patch.object(tenant, "read", lambda: SETTINGS), mock.patch.object(sys, "argv", ["clean.py", *flags]), \
                    self.assertRaises(SystemExit) as ended:
                clean.main()
            self.assertTrue(ended.exception.code)
            shown.append(said.getvalue())
        self.assertEqual(["whole.json"], [path.name for path in out.iterdir()])
        self.assertNotIn("CanaryType", shown[0])
        self.assertIn("CanaryType", shown[1])

    def runs(self, *actions, content=None):
        """A step whose actions the service gave in this order."""
        bare = SETTINGS.env_id.replace("-", "")
        content = content or f"{bare[:-2]}.{bare[-2:]}.environment.api.powerplatform" + "usercontent.com"
        flow = f"/providers/Microsoft.ProcessSimple/environments/{SETTINGS.env_id}/flows/{SETTINGS.run_flow_id}"
        rows = [{"name": name, "runName": SETTINGS.run_id, "id": f"{flow}/runs/{SETTINGS.run_id}/actions/{name}",
                 "properties": {"startTime": start, "endTime": end, "status": "Succeeded",
                                "inputsLink": {"uri": f"https://{content}/a?sig=left-out", "contentSize": 48151}}}
                for name, start, end in actions]
        shown = [{"name": row["name"], "started_at": row["properties"]["startTime"], "ended_at": row["properties"]["endTime"],
                  "duration_ms": 62342, "inputs": {"bytes": 48151, "hidden": False}} for row in rows]
        target = f"{flow}/runs/{SETTINGS.run_id}/actions?api-version=2016-11-01"
        return [step(["run", "actions", "{env}", "workflow:{run_flow}", "{run}"], [exchange(target, {"value": rows}, host=FLOW)], shown)]

    def test_a_content_on_another_host_stops_it(self):
        one = ("Loop", "2026-11-03T14:15:17Z", "2026-11-03T14:16:19Z")
        _, problems = self.cleaned(self.runs(one, content=f"{NAME}.example"))
        self.assertIn("not one of a content", str(problems[0]))

    def test_a_run_keeps_its_order_and_loses_its_times(self):
        # The later one comes first, and is told with fewer digits.
        document, problems = self.cleaned(self.runs(
            ("Loop", "2026-11-03T14:15:17.0000001Z", "2026-11-03T14:16:19.842Z"),
            ("Inner", "2026-11-03T14:15:17Z", "2026-11-03T14:16:19Z")))
        self.assertEqual([], [(str(problem), problem.shown) for problem in problems])
        text = json.dumps(document)
        for value in (SETTINGS.run_id, SETTINGS.run_flow_id, "14:1", "48151", "62342", NAME, "sig="):
            self.assertNotIn(value, text)
        loop, inner = document["steps"][0]["stdout"]["results"]
        self.assertLess(inner["started_at"][:19], loop["started_at"][:19])
        self.assertEqual(2000, loop["duration_ms"])

    def test_a_step_of_another_flow_stops_it(self):
        _, problems = self.cleaned(self.runs(("Canary", "2026-11-03T14:15:17Z", "2026-11-03T14:15:18Z")))
        told = "\n".join(map(str, problems))
        self.assertIn("not in run-flow.json", told)
        self.assertNotIn("Canary", told)

    def test_a_number_is_a_round_and_no_name_of_a_step(self):
        cleaner = clean.Cleaner(SETTINGS)
        self.assertEqual("000001-000002", cleaner.value("round", "000001-000002", "x"))
        cleaner.value("step", "123456", "x")
        self.assertIn("not in run-flow.json", str(cleaner.problems[0]))

    def test_only_a_known_content_is_kept(self):
        host = f"{SETTINGS.env_id.replace('-', '')[:-2]}.{SETTINGS.env_id[-2:]}.environment.api.powerplatform" + "usercontent.com"
        for content, kept in ((1, True), (True, False), (1.0, False), (NAME, False)):
            document, problems = self.cleaned([step(["run", "list", "{env}", "x"], [exchange("/a?sig=x", content, host=host)], {"results": []})])
            told = "\n".join(map(str, problems))
            self.assertEqual(kept, "not in CONTENTS" not in told, told)

    def test_only_the_size_of_a_known_content_is_kept(self):
        cleaner = clean.Cleaner(SETTINGS)
        self.assertEqual([9, 1, 1, 1], [cleaner.value("size", size, "x") for size in (9, 1, 47, 228898)])
        self.assertEqual([], cleaner.problems)

    def test_nested_json_and_names_as_keys(self):
        """A flow's definition is JSON in a string, and its actions are keyed by names that people chose."""
        table = {"clientdata": tables.Nested({"actions": {"*": {"type": {"Http"}, "id": "id"}}, "again": tables.Nested({"id": "id"})})}
        inner = {"actions": {"Mail Morgan": {"type": "Http", "id": STRANGER.upper()}}, "again": json.dumps({"id": STRANGER})}
        cleaner = clean.Cleaner(SETTINGS)
        made = cleaner.value(table, {"clientdata": json.dumps(inner)}, "answer")
        self.assertEqual([], cleaner.problems)
        made = json.loads(made["clientdata"])
        (name, action), = made["actions"].items()
        self.assertEqual(name, "Made-up name 1")
        self.assertEqual(action["id"], json.loads(made["again"])["id"].upper())
        self.assertTrue(action["id"].startswith(clean.MADE_UP))
        cleaner.value(table, {"clientdata": json.dumps({"canary": 1})}, "answer")
        self.assertEqual("answer.clientdata(JSON): field 1 of 1 is not in its table", str(cleaner.problems[0]))
        cleaner.value(table, {"clientdata": "canary"}, "answer")
        self.assertEqual("answer.clientdata: not JSON in a string", str(cleaner.problems[1]))

    def test_a_plan_of_an_update_keeps_no_name_time_or_other_place(self):
        cleaner = clean.Cleaner(SETTINGS)
        for name in ("Secret_step", "Secret step 2"):
            shown = f"$.properties.definition.actions{'.' + name if ' ' not in name else f'[{chr(39)}{name}{chr(39)}]'}.inputs"
            new = cleaner.kind_place(shown, "at")
            self.assertRegex(new, r"^\$\.properties\.definition\.actions\['Made-up name \d+'\]\.inputs$")
            self.assertEqual(f"changes {new}", cleaner.kind_told(f"changes {shown}", "at"))
        said = "the file says that it was read at 2026-12-30T08:09:10.123Z. Whatever was changed in the flow since then is replaced too"
        self.assertEqual(said.replace("2026-12-30T08:09:10.123Z", clean.READ_AT), cleaner.kind_told(said, "at"))
        self.assertEqual("It differs in 1 place:", cleaner.kind_told("It differs in 1 place:", "at"))
        self.assertEqual(tables.CHANGED_TEXT, cleaner.kind_name(tables.CHANGED_TEXT, "at"))
        self.assertEqual([], cleaner.problems)
        for other in ("$.properties.connectionReferences.Secret", "$.properties.definition.actions.Secret.inputs.Secret"):
            self.assertIsNone(cleaner.kind_told(f"changes {other}", "at"))
        self.assertEqual(2, len(cleaner.problems))

    def test_a_challenge_loses_its_addresses(self):
        cleaner = clean.Cleaner(SETTINGS)
        text = f'Bearer authorization_uri="https://login.example/{SETTINGS.tenant_id}", error="insufficient_claims", claims="e30="'
        self.assertEqual('Bearer error="insufficient_claims", claims="e30="', cleaner.kind_challenge(text, "x"))
        self.assertEqual("Bearer", cleaner.kind_challenge(f'Bearer realm="{SETTINGS.tenant_id}"', "x"))


class Searching(unittest.TestCase):
    """The last search has to find a value on its own, whatever the tables let through."""

    def test_every_value_is_found_in_every_encoding(self):
        def coded(raw):
            return base64.b64encode(raw).decode()

        for value in [SETTINGS.env_id, SETTINGS.env_name, SETTINGS.account, HOST, "Fabrikam Zürich"]:
            forms = {
                "plain": f"x {value} y", "capital": value.upper(), "percent": urllib.parse.quote(value, safe=""),
                "every letter": "".join(f"%{byte:02x}" for byte in value.encode()),
                "twice": urllib.parse.quote(urllib.parse.quote(f"<{value}>")),
                "base64 of percent": coded(urllib.parse.quote(f"<{value}>").encode()),
                "percent of base64": urllib.parse.quote(coded(f"??{value}>>".encode()), safe=""),
                "base64 for addresses": base64.urlsafe_b64encode(f"??{value}>>".encode()).decode().rstrip("="),
                "base64 twice": coded(coded(value.encode()).encode()),
                "utf-16": coded(value.encode("utf-16-le")), "hex": value.encode().hex(), "capital hex": value.encode().hex().upper(),
                "JSON": json.dumps(json.dumps({"x": value})), "HTML": value.replace("-", "&#45;").replace(" ", "&#32;"),
                **{f"inside {before}": coded(b"\0\1\2"[:before] + value.encode() + b"\xff\xfe") for before in range(4)},
                **{f"glued {before}": "ab" * before + coded(value.encode() + b"\xff") for before in range(3)},
            }
            if value == SETTINGS.env_id:
                bare = uuid.UUID(value)
                forms |= {"bare": bare.hex, "bare capital": bare.hex.upper(), "bytes": coded(b"\xff" + bare.bytes),
                          "bytes of .NET": coded(bare.bytes_le), "bare in base64": coded(b"\xff" + bare.hex.encode())}
            for form, text in forms.items():
                with self.subTest(value=value[:2], form=form):
                    for document in ({"a": [text]}, {text: 1}):
                        places = list(clean.left(document, SETTINGS))
                        self.assertTrue(places)
                        self.assertNotIn(text, places[0])

    def test_what_nobody_named_is_found_by_its_form(self):
        for text in [STRANGER, uuid.UUID(STRANGER).hex, base64.b64encode(STRANGER.encode()).decode(), "eyJ" + "hbGciOiJub25lIn0",
                     "someone" + "@" + "northwind.test", OTHER_HOST, "Zm9v" * 12]:
            self.assertTrue(list(clean.left([text], SETTINGS)), text[:3])
        for name in clean.tables.LONG_NAMES:
            self.assertEqual([], list(clean.left([name], SETTINGS)))
            self.assertTrue(list(clean.left(["x" * 20 + "-" + name.strip("/_") + "-" + "x" * 20], SETTINGS)), name)
            self.assertTrue(list(clean.left(["abc" + name.strip("/_") + "x" * 40], SETTINGS)), name)
        self.assertTrue(list(clean.left(["Payroll"], SETTINGS, ["payroll"])))
        self.assertTrue(list(clean.left(["for Dana."], SETTINGS)))
        self.assertEqual([], list(clean.left(["Danaide", "Contoso Dev", "alex@contoso.example", "Default"], SETTINGS, ["default"])))

    def test_the_recordings_in_the_repository_pass(self):
        for path in sorted(clean.RECORDINGS.glob("*.json")):
            self.assertEqual([], list(clean.left(json.loads(path.read_text()), SETTINGS)), path.name)


class Drift(Folder):
    def test_a_form_that_changed_is_told_without_values(self):
        document, _ = self.cleaned(good())

        def told(change):
            steps = good()
            change(steps)
            return "\n".join(drift.differences(document, clean.capture(self.capture(steps))[1]))

        def record(steps):
            return steps[2][1][0]["response"]["json"]

        self.assertEqual("", told(lambda steps: None))
        self.assertEqual("", told(lambda steps: record(steps).update(displayName="Canary")))
        for change, expected in [
            (lambda steps: record(steps).update(canary="canary"), "+ .(a name that no table has): text"),
            (lambda steps: record(steps).update(url=7), "+ url: number"),
            (lambda steps: record(steps).pop("geo"), "- geo: text"),
            (lambda steps: record(steps).update(state="Canary"), "+ state: a word that no table has"),
            (lambda steps: steps[2][1][0].update(status=404), "+ GET power-platform-api /environmentmanagement/environments/{id}"),
            (lambda steps: steps[1][1][0]["response"]["json"]["error"].update(code="Canary"), "+ error code: one that no table has"),
            (lambda steps: steps[1][1][0].update(target="/canary"), "a route that no table has"),
            (lambda steps: steps[1][1][0].update(response={"notJson": 7}), "error code: none"),
            (lambda steps: steps[2][0].update(exit=4), "exit 0 became 4"),
            (lambda steps: steps.pop(), "other commands"),
        ]:
            found = told(change)
            self.assertIn(expected, found)
            for value in ("canary", *SETTINGS.words()):
                self.assertNotIn(value.casefold(), found.casefold())


class Headers(dict):
    def __contains__(self, name):
        return dict.__contains__(self, name.lower())


class Recording(Folder):
    def flow(self, host, method="GET", answer=b"{}", port=443, query="?sig=canary-signature"):
        token = "canary-token-0001"
        request = types.SimpleNamespace(
            pretty_host=host, host=host, port=port, method=method, path=LIST + query, content=b"",
            headers=Headers({"accept": "application/json", "authorization": f"Bearer {token}", "cookie": "a=canary+cookie"}))
        response = types.SimpleNamespace(
            status_code=200, content=answer, headers=Headers({"set-cookie": "b=canary/setting; path=/", "date": "canary-date"}))
        return types.SimpleNamespace(request=request, response=response, kill=lambda: self.killed.append(method))

    def setUp(self):
        super().setUp()
        self.killed, self.elsewhere = [], False
        (self.folder / "step").write_text("001")

    def test_no_secret_reaches_the_disk(self):
        recorder = addon.Recorder(self.folder, False)
        secret = {"access_token": "canary-access", "list": ["eyJ" + "canaryhead.canarybody.canarysign"]}
        recorder.response(self.flow(PLATFORM, answer=json.dumps(secret).encode()))
        recorder.response(self.flow(HOST, answer=b"<html>canary page</html>"))
        paths = sorted(self.folder.glob("001-*.json"))
        self.assertEqual(2, len(paths))
        for path in paths:
            self.assertNotIn("canary", path.read_text())
            self.assertNotIn("cookie", path.read_text())
            self.assertNotIn("authorization", path.read_text())
        recorder.response(self.flow(PLATFORM, answer=b'{"echo": "canary-token-0001"}'))
        self.assertEqual(2, len(list(self.folder.glob("001-*.json"))))
        self.assertTrue((self.folder / "refused").exists())

    def test_a_token_in_another_form_is_not_written_either(self):
        import base64
        once = base64.b64encode(b"canary-token-0001").decode()
        for form in (base64.b64encode(b"x" + b"canary-token-0001").decode(), base64.b64encode(once.encode()).decode(),
                     "canary-token-0001", "canary%2Dtoken%2d0001", "canary%252Dtoken%252D0001", "canary%2bcookie",
                     "canary%2Fsetting"):
            (self.folder / "refused").unlink(missing_ok=True)
            recorder = addon.Recorder(self.folder, False)
            recorder.response(self.flow(PLATFORM, answer=json.dumps({"echo": form}).encode()))
            self.assertEqual([], list(self.folder.glob("001-*")))
            self.assertTrue((self.folder / "refused").exists())

    def test_a_cut_token_is_hidden(self):
        cut = "eyJ" + "canaryhead.canarybody"
        for text in (cut, cut + ".canarya.canaryb.canaryc", "AccountKey=canary"):
            self.assertNotIn("canary", addon.hide(text))

    def test_only_known_hosts_are_connected_to(self):
        recorder = addon.Recorder(self.folder, True)
        for host in (PLATFORM, HOST, "login.microsoftonline.com"):
            recorder.http_connect(self.flow(host, "CONNECT"))
        self.assertEqual([], self.killed)
        recorder.http_connect(self.flow("graph.microsoft.com", "CONNECT"))
        recorder.http_connect(self.flow(PLATFORM, "CONNECT", port=8443))
        self.assertEqual(["CONNECT"] * 2, self.killed)

    def test_each_filter_is_a_list_of_its_own(self):
        recorder = addon.Recorder(self.folder, False)
        def left(query):
            flow = self.flow(FLOW, answer=b'{"value": [{"name": "one", "type": "a"}]}', query=query)
            recorder.response(flow)
            return len(json.loads(flow.response.content)["value"])
        self.assertEqual([1, 1, 0], [left(query) for query in ("?$filter=a", "?$filter=b", "?$filter=a&$skiptoken=c")])

    def test_a_request_without_an_answer_spoils_the_run(self):
        addon.Recorder(self.folder, False).error(self.flow(PLATFORM))
        self.assertTrue((self.folder / "refused").exists())

    def test_a_secret_in_json_in_a_string_is_hidden(self):
        inner = json.dumps({"access_token": "canary", "kept": 1})
        self.assertEqual({"kept": 1, "access_token": addon.GONE}, json.loads(addon.hide(inner)))
        self.assertEqual('{"kept":   1}', addon.hide('{"kept":   1}'))

    def test_a_list_does_not_say_how_long_it_is(self):
        def row(name, kind):
            return {"id": name, "displayName": name, "type": kind}
        rows = [row("a", "Sandbox"), row("b", "Sandbox"), row("c", "Trial"), row("ours", "Sandbox"), row("paflow-x", "Sandbox")]
        flow = self.flow(PLATFORM, answer=json.dumps({"value": rows, "nextLink": "x"}).encode())
        recorder = addon.Recorder(self.folder, False, "OURS")
        recorder.response(flow)
        # `paflow` gets the same list as the recording.
        given = json.loads(flow.response.content)
        self.assertEqual(["a", "c", "ours", "paflow-x"], [one["id"] for one in given["value"]])
        self.assertEqual("x", given["nextLink"])
        written = json.loads(next(self.folder.glob("001-*")).read_text())
        self.assertEqual(given, written["response"]["json"])

    def test_a_refused_request_is_stopped_before_anything_else(self):
        other = self.flow("graph.microsoft.com", "PATCH")
        addon.Recorder(self.folder, False).request(other)
        self.assertEqual(["PATCH"], self.killed)
        self.killed.clear()
        recorder = addon.Recorder(self.folder / "gone", False)
        with self.assertRaises(OSError):
            recorder.request(self.flow(PLATFORM, "PATCH"))
        self.assertEqual(["PATCH"], self.killed)

    def test_other_hosts_are_not_recorded(self):
        recorder = addon.Recorder(self.folder, False)
        for host in ("login.microsoftonline.com", "login.windows.net", "graph.microsoft.com", PLATFORM + ".evil.example"):
            recorder.response(self.flow(host))
        self.assertEqual([], list(self.folder.glob("001-*")))

    def test_a_scenario_that_reads_cannot_write(self):
        addon.Recorder(self.folder, False).request(self.flow(PLATFORM))
        self.assertEqual([], self.killed)
        addon.Recorder(self.folder, False).request(self.flow(PLATFORM, "PATCH"))
        self.assertEqual(["PATCH"], self.killed)
        # One that writes sends only the CHANGES, and only to the flows of the variables.
        self.killed.clear()
        named = {f"PAFLOW_LIVE_{name}": value for name, value in VARIABLES.items()}
        row = "/api/data/v9.2/workflows({})"
        flows = "/providers/Microsoft.ProcessSimple/environments/{}/flows/{}"
        with mock.patch.dict(os.environ, named):
            home, off = f"Default-{SETTINGS.tenant_id}", {"statecode": 0, "statuscode": 1}
            stop, own = flows + "/stop", row.format(SETTINGS.flow_id)
            one = 'W/"7"'
            for host, method, path, body, tag, passes, *command in [
                    (HOST, "PATCH", own, off, one, True),
                    (HOST, "PATCH", own, off, "", False),
                    (HOST, "PATCH", own, off, "*", False),
                    (HOST, "PATCH", own, {"statecode": 1, "statuscode": 2}, one, False),
                    (HOST, "PATCH", own, {**off, "name": "x"}, one, False),
                    (HOST, "PATCH", own, None, one, False),
                    (HOST, "PATCH", row.format(SETTINGS.bare_flow_id), off, one, False),
                    (HOST, "PATCH", row.format(STRANGER), off, one, False),
                    ("contoso.crm4.dynamics.com", "PATCH", own, off, one, False),
                    (HOST, "DELETE", own, None, one, False),
                    (HOST, "DELETE", own, None, one, True, "delete"),
                    (HOST, "DELETE", own, None, "", False, "delete"),
                    (HOST, "DELETE", row.format(STRANGER), None, one, False, "delete"),
                    (HOST, "PATCH", own, off, one, False, "delete"),
                    (FLOW, "DELETE", flows.format(home, SETTINGS.bare_flow_id), None, "", True, "delete"),
                    (FLOW, "DELETE", flows.format(home, SETTINGS.bare_flow_id), None, "", False),
                    (FLOW, "DELETE", flows.format(home, STRANGER), None, "", False, "delete"),
                    (FLOW, "POST", stop.format(home, SETTINGS.bare_flow_id), None, "", True),
                    (FLOW, "POST", stop.format(home, SETTINGS.bare_flow_id), {"a": 1}, "", False),
                    (FLOW, "POST", stop.format(SETTINGS.env_id, SETTINGS.bare_flow_id), None, "", False),
                    (FLOW, "POST", stop.format(home, STRANGER), None, "", False),
                    (HOST, "POST", stop.format(home, SETTINGS.bare_flow_id), None, "", False),
                    (FLOW, "POST", flows.format(home, SETTINGS.bare_flow_id) + "/start", None, "", False),
                    (FLOW, "POST", flows.format(home, SETTINGS.bare_flow_id) + "/start", None, "", True, "enable"),
                    (FLOW, "POST", flows.format(home, STRANGER) + "/start", None, "", False, "enable"),
                    (FLOW, "POST", flows.format(home, SETTINGS.bare_flow_id) + f"/runs/{SETTINGS.run_id}/cancel", None, "", True, "cancel"),
                    (FLOW, "POST", flows.format(home, SETTINGS.bare_flow_id) + "/runs/08584000000000000000000000009CU00/cancel", None, "", False, "cancel"),
                    (HOST, "PATCH", own, {"statecode": 1, "statuscode": 2}, one, True, "enable"),
                    (HOST, "PATCH", own, {"statecode": 1, "statuscode": 2}, one, False),
                    (HOST, "PATCH", own, off, one, False, "enable"),
                    (FLOW, "POST", stop.format(home, SETTINGS.bare_flow_id).replace("/environments", "/scopes/admin/environments"),
                     None, "", True, "admin disable"),
                    (FLOW, "DELETE", flows.format(home, SETTINGS.bare_flow_id).replace("/environments", "/scopes/admin/environments"),
                     None, "", False, "delete"),
                    (FLOW, "DELETE", flows.format(home, SETTINGS.bare_flow_id).replace("/environments", "/scopes/admin/environments"), None, "", True, "admin delete"),
                    (FLOW, "DELETE", flows.format(home, SETTINGS.bare_flow_id).replace("/environments", "/scopes/admin/environments"), None, "", False, "admin disable"),
                    (FLOW, "DELETE", flows.format(home, STRANGER).replace("/environments", "/scopes/admin/environments"), None, "", False, "admin delete"),
                    (FLOW, "DELETE", flows.format(SETTINGS.env_id, SETTINGS.bare_flow_id).replace("/environments", "/scopes/admin/environments"),
                     None, "", False, "admin delete"),
                    (FLOW, "DELETE", flows.format(home, SETTINGS.bare_flow_id), None, "", False, "admin delete"),
                    (FLOW, "POST", stop.format(home, STRANGER).replace("/environments", "/scopes/admin/environments"), None, "", False, "admin disable"),
                    (FLOW, "POST", stop.format(home, SETTINGS.bare_flow_id).replace("/environments", "/scopes/admin/environments"), None, "", False, "admin delete"),
                    (PLATFORM, "PATCH", LIST, None, "", False)]:
                def send():
                    request = self.flow(host, method)
                    request.request.path = path + "?x=1"
                    request.request.content = json.dumps(body).encode() if body else b""
                    if self.elsewhere:
                        request.request.host = "contoso.crm4.dynamics.com"
                    if tag:
                        request.request.headers["if-match"] = tag
                    self.killed.clear()
                    addon.Recorder(self.folder, True).request(request)
                    return not self.killed
                permit = self.folder / addon.PERMIT
                service = "flow-service" if host == FLOW else "dataverse"
                # The permit for the other flow does not count.
                other = {"flow-service": "dataverse", "dataverse": "flow-service"}[service]
                permit.write_text(addon.permit_text((command or ["disable"])[0], other, tag))
                self.assertFalse(send(), path)
                # A request that goes elsewhere than it says is not one of them.
                permit.write_text(addon.permit_text((command or ["disable"])[0], service, tag))
                self.elsewhere = True
                self.assertFalse(send(), path)
                self.elsewhere = False
                permit.unlink()
                # Nothing without the permit, and one change with it.
                self.assertFalse(send(), path)
                permit.write_text(addon.permit_text((command or ["disable"])[0], service, tag))
                self.assertEqual(passes, send(), (path, body, tag))
                self.assertFalse(send(), path)
                permit.unlink(missing_ok=True)

    def test_a_definition_is_sent_only_as_the_file_has_it(self):
        named = {f"PAFLOW_LIVE_{name}": value for name, value in VARIABLES.items()}
        content = {"properties": {"on": True, "size": 1.5, "definition": {"actions": {"Note": {"type": "Compose", "inputs": "a"}}}}}
        path = f"/api/data/v9.2/workflows({SETTINGS.flow_id})"
        other = json.loads(json.dumps(content).replace('"a"', '"b"'))
        with mock.patch.dict(os.environ, named):
            for body, there, tag, passes in [
                    ({"clientdata": json.dumps(content, indent=1)}, True, 'W/"7"', True),
                    ({"clientdata": json.dumps(content)}, True, "", False),
                    ({"clientdata": json.dumps(content)}, True, 'W/"8"', False),
                    ({"clientdata": json.dumps(content).replace("1.5", '{"fraction": "1.5"}')}, True, 'W/"7"', False),
                    ({"clientdata": json.dumps(content)}, False, 'W/"7"', False),
                    ({"clientdata": json.dumps(other)}, True, 'W/"7"', False),
                    ({"clientdata": json.dumps(content), "name": "x"}, True, 'W/"7"', False),
                    ({"clientdata": content}, True, 'W/"7"', False),
                    ({"clientdata": json.dumps(content).replace("1.5", "1.50000000000000001")}, True, 'W/"7"', False),
                    ({"clientdata": json.dumps(content).replace("true", "1")}, True, 'W/"7"', False),
                    ({"clientdata": json.dumps(content).replace('"on"', '"on": false, "on"')}, True, 'W/"7"', False),
                    ({"statecode": 0, "statuscode": 1}, True, 'W/"7"', False)]:
                # The plan was made from this version.
                version = 'W/"7"'
                (self.folder / addon.CONTENT).unlink(missing_ok=True)
                if there:
                    (self.folder / addon.CONTENT).write_text(json.dumps(content))
                (self.folder / addon.PERMIT).write_text(addon.permit_text("update", "dataverse", version))
                request = self.flow(HOST, "PATCH")
                request.request.path, request.request.content = path, json.dumps(body).encode()
                if tag:
                    request.request.headers["if-match"] = tag
                self.killed.clear()
                addon.Recorder(self.folder, True).request(request)
                self.assertEqual(passes, not self.killed, body)

    def test_an_update_without_a_row_sends_the_definition_and_the_connections_of_its_file_alone(self):
        named = {"PAFLOW_LIVE_ORG_HOST": HOST, "PAFLOW_LIVE_FLOW_ID": SETTINGS.flow_id, "PAFLOW_LIVE_TENANT_ID": SETTINGS.tenant_id,
                 "PAFLOW_LIVE_BARE_FLOW_ID": SETTINGS.bare_flow_id}
        there = {"definition": {"actions": {"Note": {"type": "Compose", "inputs": "a"}}}, "connectionReferences": {}, "state": "Stopped"}
        sent = {name: there[name] for name in ("definition", "connectionReferences")}
        path = "/providers/Microsoft.ProcessSimple/environments/Default-{}/flows/{}".format
        own = path(SETTINGS.tenant_id, SETTINGS.bare_flow_id)
        other = {**sent, "definition": {"actions": {}}}
        with mock.patch.dict(os.environ, named):
            for body, to, tag, passes in [
                    ({"properties": sent}, own, "", True),
                    ({"properties": sent}, own, 'W/"7"', False),
                    ({"properties": sent}, path(SETTINGS.tenant_id, SETTINGS.flow_id), "", False),
                    ({"properties": sent}, path(SETTINGS.env_id, SETTINGS.bare_flow_id), "", False),
                    ({"properties": other}, own, "", False),
                    ({"properties": {"definition": sent["definition"]}}, own, "", False),
                    ({"properties": there}, own, "", False),
                    ({"properties": sent, "name": "x"}, own, "", False)]:
                (self.folder / addon.CONTENT).write_text(json.dumps(there))
                (self.folder / addon.PERMIT).write_text(addon.permit_text("update", "flow-service", ""))
                request = self.flow(tables.HOSTS["flow-service"], "PATCH")
                request.request.path, request.request.content = to + "?api-version=2016-11-01", json.dumps(body).encode()
                if tag:
                    request.request.headers["if-match"] = tag
                self.killed.clear()
                addon.Recorder(self.folder, True).request(request)
                self.assertEqual(passes, not self.killed, (body, to, tag))
            # A file that lacks something permits nothing, and does not stop the proxy.
            (self.folder / addon.CONTENT).write_text(json.dumps({"definition": sent["definition"]}))
            (self.folder / addon.PERMIT).write_text(addon.permit_text("update", "flow-service", ""))
            request = self.flow(tables.HOSTS["flow-service"], "PATCH")
            request.request.path, request.request.content = own, json.dumps({"properties": sent}).encode()
            self.killed.clear()
            addon.Recorder(self.folder, True).request(request)
            self.assertTrue(self.killed)

    def test_an_update_is_permitted_for_the_file_of_its_plan_alone(self):
        seen = []

        def program(command, **_):
            permitted = self.folder / addon.CONTENT
            seen.append(json.loads(permitted.read_text()) if permitted.exists() else None)
            (self.folder / f"{len(seen):03}-1.json").write_text("{}")
            plan = {"results": {"same": True, "plan": {
                "target": {"name": "paflow-01", "flow": SETTINGS.flow_id, "state": self.state, "applies": self.applies}, "digest": "0", "if_match": 'W/"7"', "effects": [self.effect]}}}
            return types.SimpleNamespace(returncode=0, stdout=json.dumps(plan), stderr="")

        one = "Replaces the definition. It differs in 1 place:"
        off = "once the flow is turned on"
        self.state, self.effect, self.applies = "off", one, off

        def content(text):
            return {"properties": {"definition": {"actions": {"Note": {"type": "Compose", "inputs": text}}}}}

        (self.folder / clean.SAVED_DEFINITION).write_text(json.dumps({"content": content("before")}))
        change = ("flow", "update", "{env}", "workflow:{flow}", "--definition")
        with mock.patch.object(run.subprocess, "run", program), mock.patch("builtins.print"):
            paflow = run.Run("paflow", self.folder, {}, SETTINGS, True)
            for file, more in (("{changed}", "--dry-run"), ("{saved}", "--yes"), ("{changed}", "--yes"), ("{changed}", "--yes"),
                               ("{saved}", "--dry-run"), ("{saved}", "--yes")):
                paflow(*change, file, more)
            # On, or changed by somebody else meanwhile: the plan approves nothing. Neither does a result that is another one.
            for self.state, self.effect, self.applies in (
                    ("on", one, off), ("off", one, "to the next run"), ("off", one.replace("1 place", "2 places"), off)):
                with self.assertRaises(run.Stopped):
                    paflow(*change, "{saved}", "--dry-run")
                self.assertFalse(paflow.checked)
            for wrong in ({"same": False}, {"same": 1}, {"other": None}, {"same": lambda value: not value}):
                with self.assertRaises(run.Stopped):
                    paflow("flow", "diff", "{env}", "workflow:{flow}", "{saved}", shows=wrong)
            paflow("flow", "diff", "{env}", "workflow:{flow}", "{saved}", shows={"same": True})
        self.assertEqual([None, None, content(tables.CHANGED_TEXT), None, None, content("before")], seen[:6])
        for text in (tables.CHANGED_TEXT, tables.CHANGED_TEXT.upper(), {"a": 1}):
            with self.assertRaises(run.Stopped), mock.patch("builtins.print"):
                run.another_text(json.dumps({"content": content(text)}))

    def test_the_reads_of_who_has_a_flow_are_not_shortened(self):
        def row(who, role):
            return {"name": who, "properties": {"roleName": role, "principal": {"id": who, "type": "User"}}}

        recorder = addon.Recorder(self.folder, True)
        flow = "/providers/Microsoft.ProcessSimple/scopes/admin/environments/e/flows/f"
        for path, rows, kept in [
                (f"{flow}/permissions?x=1", [row("a", "Owner"), row("b", "CanEdit"), row("c", "CanEdit")], 3),
                ("/api/data/v9.2/systemusers?$filter=x", [{"systemuserid": "a", "fullname": "A"}, {"systemuserid": "b", "fullname": "B"}], 2),
                ("/api/data/v9.2/teams?$filter=x", [{"teamid": "a", "name": "A"}, {"teamid": "b", "name": "B"}], 2),
                (flow.replace("/flows/f", "/v2/flows"), [{"name": "a"}, {"name": "b"}], 1)]:
            # And not in the next read of the same step either.
            for _ in range(2):
                request = self.flow(FLOW, "GET")
                request.request.path = path
                request.response = types.SimpleNamespace(content=json.dumps({"value": rows}).encode())
                recorder.shorten(request, "001")
                self.assertEqual(kept, len(json.loads(request.response.content)["value"]), path)
                kept = kept if kept > 1 else 0

    def test_a_recorded_co_owner_is_cleaned(self):
        me, there = SETTINGS.user_id, planted("the person in Dataverse")
        base = f"/providers/Microsoft.ProcessSimple/scopes/admin/environments/{SETTINGS.env_id}/flows/{SETTINGS.flow_id}"
        body = {"put": [{"properties": {"principal": {"id": me, "type": "User"}, "roleName": "CanEdit"}}]}
        rights = max(tables.RIGHTS, key=len)
        share = urllib.parse.quote(json.dumps({"@odata.id": f"workflows({SETTINGS.flow_id})"}, separators=(",", ":")))
        users = urllib.parse.urlencode({"$select": tables.USER_COLUMNS, "$filter": f"azureactivedirectoryobjectid eq {me}"})
        steps = [step(["admin", "flow", "add-co-owner", "{env}", "workflow:{flow}", "--user", "{person}", "--yes"], [
            exchange(f"/api/data/v9.2/systemusers?{users}", {"value": [{
                "systemuserid": there, "ownerid": there, "fullname": "Dana Quill", "isdisabled": False, "azureactivedirectoryobjectid": me}]}, host=HOST),
            exchange(f"/api/data/v9.2/RetrieveSharedPrincipalsAndAccess(Target=@flow)?@flow={share}", {"PrincipalAccesses": [{
                "AccessMask": rights, "Principal": {"@odata.type": "#Microsoft.Dynamics.CRM.systemuser", "ownerid": there}}]}, host=HOST),
            exchange(f"{base}/permissions?api-version=2016-11-01", {"value": [{"name": me, "properties": {
                "roleName": "CanEdit", "principal": {"id": me, "type": "User"}}}]}, host=FLOW),
            exchange(f"{base.replace(SETTINGS.flow_id, SETTINGS.flow_service_id)}/modifyPermissions?api-version=2016-11-01", None, host=FLOW, method="POST", request={"json": body}),
        ], {"write": "applied", "delivered": "yes", "read": "as-intended", "answer": {"kind": "accepted", "status": 200}, "plan": {
            "command": "admin flow add-co-owner", "method": "POST", "body": body,
            "target": {"flow": SETTINGS.flow_id, "name": SETTINGS.flow_name, "person": "Dana Quill", "person's id": me},
            "effects": [f'Makes "Dana Quill" a co-owner of "{SETTINGS.flow_name}", in the flow service and in Dataverse.'],
            "warnings": ["a co-owner can read, change, turn on, share and delete the flow, and see its runs with what was in them"]}})]
        document, problems = self.cleaned(steps)
        self.assertEqual([], [(str(problem), problem.shown) for problem in problems])
        text = json.dumps(document).casefold()
        for value in ("quill", me, there, SETTINGS.flow_id, SETTINGS.flow_service_id):
            self.assertNotIn(value.casefold(), text)
        self.assertIn("modifypermissions", text)

    def test_only_the_person_who_is_signed_in_becomes_a_co_owner(self):
        path = tables.MODIFY.replace("{id}", "{}")
        ours = path.format(SETTINGS.env_id, SETTINGS.flow_service_id)

        def put(person, role="CanEdit"):
            return {"put": [{"properties": {"principal": {"id": person, "type": "User"}, "roleName": role}}]}

        def out(person):
            return {"delete": [{"id": person}]}

        me, add, remove = SETTINGS.user_id.lower(), "admin add-co-owner", "admin remove-co-owner"
        both = {**put(me), **out(me)}
        with mock.patch.dict(os.environ, {f"PAFLOW_LIVE_{name}": value for name, value in VARIABLES.items()}):
            for command, at, body, passes in [
                    (add, ours, put(me), True), (remove, ours, out(me), True), (add, ours, out(me), False), (remove, ours, put(me), False),
                    (add, ours, put(STRANGER), False), (remove, ours, out(STRANGER), False), (add, ours, put(me, "CanView"), False), (add, ours, both, False),
                    (add, path.format(SETTINGS.env_id, STRANGER), put(me), False), (add, path.format(SETTINGS.env_id, SETTINGS.flow_id), put(me), False), (add, ours.replace("scopes/admin/", ""), put(me), False),
                    (add, path.format(f"Default-{SETTINGS.tenant_id}", SETTINGS.bare_flow_id), put(me), False)]:
                (self.folder / addon.PERMIT).write_text(addon.permit_text(command, "flow-service", ""))
                request = self.flow(FLOW, "POST")
                request.request.path, request.request.content = at, json.dumps(body).encode()
                self.killed.clear()
                addon.Recorder(self.folder, True).request(request)
                self.assertEqual(passes, not self.killed, (command, at, body))

    def test_only_the_variable_made_for_tests_gets_only_the_two_texts(self):
        path = "/api/data/v9.2/environmentvariablevalues"
        ours, tag = f"{path}({SETTINGS.variable_value_id})", 'W/"7"'
        first, second = ({"value": text} for text in tables.VALUE_TEXTS)
        with mock.patch.dict(os.environ, {f"PAFLOW_LIVE_{name}": value for name, value in VARIABLES.items()}):
            for verb, at, body, version, passes in [
                    ("PATCH", ours, first, tag, True), ("PATCH", ours, second, tag, True), ("PATCH", ours, {"value": "another"}, tag, False),
                    ("PATCH", ours, {**first, "statecode": 0}, tag, False), ("PATCH", ours, first, "", False), ("PATCH", ours, first, "*", False),
                    ("PATCH", ours, first, 'W/"8"', False), ("PATCH", f"{path}({STRANGER})", first, tag, False), ("POST", path, first, "", False),
                    ("DELETE", ours, first, tag, False), ("PATCH", f"/api/data/v9.2/workflows({SETTINGS.flow_id})", first, tag, False)]:
                (self.folder / addon.PERMIT).write_text(addon.permit_text("set", "dataverse", tag, body["value"]))
                request = self.flow(HOST, verb)
                request.request.path, request.request.content = at, json.dumps(body).encode()
                request.request.headers = {"if-match": version} if version else {}
                self.killed.clear()
                addon.Recorder(self.folder, True).request(request)
                self.assertEqual(passes, not self.killed, (verb, at, body, version))

    def test_only_the_reference_made_for_tests_gets_only_the_two_connections(self):
        path, tag = "/api/data/v9.2/connectionreferences", 'W/"7"'
        ours = f"{path}({SETTINGS.reference_id})"
        first, second = ({"connectionid": one} for one in (SETTINGS.first_connection, SETTINGS.second_connection))
        with mock.patch.dict(os.environ, {f"PAFLOW_LIVE_{name}": value for name, value in VARIABLES.items()}):
            for at, body, version, passes in [
                    (ours, first, tag, True), (ours, second, tag, True), (ours, {"connectionid": "0" * 32}, tag, False), (ours, {"connectionid": None}, tag, False),
                    (ours, first, "", False), (ours, first, 'W/"8"', False), (f"{path}({STRANGER})", first, tag, False)]:
                (self.folder / addon.PERMIT).write_text(addon.permit_text("bind", "dataverse", tag, body["connectionid"]))
                request = self.flow(HOST, "PATCH")
                request.request.path, request.request.content = at, json.dumps(body).encode()
                request.request.headers = {"if-match": version} if version else {}
                self.killed.clear()
                addon.Recorder(self.folder, True).request(request)
                self.assertEqual(passes, not self.killed, (at, body, version))
            # A permit for the one does not let the other through.
            (self.folder / addon.PERMIT).write_text(addon.permit_text("bind", "dataverse", tag, SETTINGS.second_connection))
            request = self.flow(HOST, "PATCH")
            request.request.path, request.request.content, request.request.headers = ours, json.dumps(first).encode(), {"if-match": tag}
            self.killed.clear()
            addon.Recorder(self.folder, True).request(request)
            self.assertTrue(self.killed)
        one = run.Run("paflow", self.folder, {}, SETTINGS, True)
        one.one_of_the_two_connections({"bound to": SETTINGS.second_connection})
        with self.assertRaises(run.Stopped):
            one.one_of_the_two_connections({"bound to": "0" * 32})

    def test_a_value_of_somebody_else_is_not_replaced(self):
        for rows, passes in [([{"value": tables.VALUE_TEXTS[1]}], True), ([{"value": "a third"}], False), ([{"value": None}], False), ([], False)]:
            read = exchange("/api/data/v9.2/environmentvariablevalues?$filter=x", {"value": rows}, host=HOST)
            (self.folder / "001-00001.json").write_text(json.dumps(read))
            one = run.Run("paflow", self.folder, {}, SETTINGS, True)
            if passes:
                one.one_of_the_two_texts(1)
                continue
            with self.assertRaises(run.Stopped):
                one.one_of_the_two_texts(1)

    def test_a_co_owner_gets_the_permit_of_the_plan_for_that_person(self):
        permits = []

        def program(command, **_):
            permit = self.folder / addon.PERMIT
            permits.append(permit.read_text() if permit.exists() else None)
            (self.folder / f"{len(permits):03}-1.json").write_text(json.dumps(ONE_FLOW))
            plan = {"results": {"plan": {"target": {"name": "paflow-01", "flow": SETTINGS.flow_id}, "digest": "0"}}}
            return types.SimpleNamespace(returncode=0, stdout=json.dumps(plan), stderr="")

        def change(what, person):
            return "admin", "flow", what, "{env}", "workflow:{flow}", "--user", person

        with mock.patch.object(run.subprocess, "run", program), mock.patch("builtins.print"):
            paflow = run.Run("paflow", self.folder, {}, SETTINGS, True)
            paflow(*change("add-co-owner", "{person}"), "--dry-run")
            paflow(*change("add-co-owner", "{unknown}"), "--yes")
            paflow(*change("remove-co-owner", "{person}"), "--yes")
            paflow(*change("add-co-owner", "{person}"), "--yes")
            paflow(*change("add-co-owner", "{person}"), "--yes")
        self.assertEqual([None, None, None, addon.permit_text("admin add-co-owner", "flow-service", ""), None], permits)

    def test_the_two_ids_have_to_be_of_one_flow(self):
        paflow = run.Run("paflow", self.folder, {}, SETTINGS, True)
        inner = {"workflowEntityId": SETTINGS.flow_id}
        another = {**ONE_FLOW, "response": {"json": {"name": STRANGER, "properties": inner}}}
        with mock.patch("builtins.print"):
            for exchanges in ([], [{}], [another], [ONE_FLOW, another], [another, ONE_FLOW], [{**ONE_FLOW, "status": 404}], [{**ONE_FLOW, "host": HOST}],
                              [{**ONE_FLOW, "method": "POST"}], [{**ONE_FLOW, "target": ONE_FLOW["target"].replace(SETTINGS.flow_id, STRANGER)}],
                              [{**ONE_FLOW, "response": None}], [{**ONE_FLOW, "response": {"json": [1]}}],
                              [{**ONE_FLOW, "response": {"json": {"name": SETTINGS.flow_service_id, "properties": {"workflowEntityId": STRANGER}}}}]):
                for old in self.folder.glob("001-*.json"):
                    old.unlink()
                for number, one in enumerate(exchanges):
                    (self.folder / f"001-{number}.json").write_text(json.dumps(one))
                with self.assertRaises(run.Stopped):
                    paflow.one_flow_in_both_services(1)
            (self.folder / "001-0.json").write_text(json.dumps(ONE_FLOW))
            paflow.one_flow_in_both_services(1)

    def test_a_co_owner_who_never_was_one_is_not_taken_back(self):
        """The service refused the change that the proxy let through."""
        def program(command, **_):
            self.count += 1
            (self.folder / f"{self.count:03}-1.json").write_text(json.dumps(ONE_FLOW))
            plan = {"plan": {"target": {"name": "paflow-01", "flow": SETTINGS.flow_id}, "digest": "0"}}
            if "remove-co-owner" in command:
                plan = {"write": "not_needed"}
            (self.folder / addon.PERMIT).unlink(missing_ok=True)
            code = 0 if "--dry-run" in command else 1 if "--expect-digest" in command else 3
            return types.SimpleNamespace(returncode=code, stdout=json.dumps({"results": plan}), stderr="")

        self.count = 0
        with mock.patch.object(run.subprocess, "run", program), mock.patch("builtins.print") as said:
            paflow = run.Run("paflow", self.folder, {}, SETTINGS, True)
            with self.assertRaises(run.Stopped):
                run.scenarios.admin_co_owner(paflow)
            self.assertTrue(paflow.sent)
            run.put_back(run.scenarios.admin_co_owner, paflow)
            self.assertIn("is as it was", said.call_args[0][0])

    def test_a_flow_is_put_back_after_a_stop_in_the_middle(self):
        """The flow is `held`, and each update that is approved changes it. The step that fails is named by its number."""
        def content(text):
            return {"properties": {"definition": {"actions": {"Note": {"type": "Compose", "inputs": text}}}}}

        def program(command, **_):
            self.count += 1
            (self.folder / f"{self.count:03}-1.json").write_text("{}")
            words = command[1:]
            if "--out" in words:
                Path(words[words.index("--out") + 1]).write_text(json.dumps({"content": content("before")}))
            results = {}
            if words[1] in ("diff", "update"):
                file = Path(words[words.index("--definition") + 1] if words[1] == "update" else words[4])
                text = json.loads(file.read_text())["content"]["properties"]["definition"]["actions"]["Note"]["inputs"]
                same = text == self.held
                results = {"same": same, "content": [] if same else [{"change": "changed", "path": "$.properties.definition.actions.Note.inputs"}],
                           "write": "not_needed"}
                if "--dry-run" in words:
                    results["plan"] = {"target": {"name": "paflow-01", "flow": SETTINGS.flow_id, "state": "off", "applies": "once the flow is turned on"},
                                       "digest": "0", "if_match": 'W/"7"', "effects": ["Replaces it. It differs in 1 place:"]}
            code = 0
            if words[1] == "update" and words[-2] == "--yes" and not same:
                code = 3
            elif "--expect-digest" in words:
                (self.folder / addon.PERMIT).unlink()
                self.held = text
            if self.count == self.fails:
                if self.late:
                    raise run.subprocess.TimeoutExpired(command, 400)
                code = 1
            return types.SimpleNamespace(returncode=code, stdout=json.dumps({"results": results}), stderr="")

        with mock.patch.object(run.subprocess, "run", program), mock.patch("builtins.print") as said:
            # At the change itself, whose answer was lost, and at each look after it.
            for self.fails, stops, self.late in ((None, False, False), (5, True, False), (5, True, True), (6, True, False), (6, True, True),
                                                 (7, True, False), (8, True, False), (9, True, False), (11, True, False),
                                                 (12, True, False), (12, True, True), (13, True, False), (15, True, False)):
                self.count, self.held = 0, "before"
                for file in (clean.SAVED_DEFINITION, clean.CHANGED_DEFINITION):
                    (self.folder / file).unlink(missing_ok=True)
                paflow = run.Run("paflow", self.folder, {}, SETTINGS, True)
                try:
                    run.scenarios.flow_update(paflow)
                    self.assertFalse(stops)
                except run.Stopped:
                    self.assertTrue(stops)
                    self.assertEqual("before" if self.fails >= 12 else tables.CHANGED_TEXT, self.held)
                    said.reset_mock()
                    run.put_back(run.scenarios.flow_update, paflow)
                    self.assertIn("is as it was", said.call_args[0][0])
                    self.assertFalse(paflow.good)
                self.assertEqual("before", self.held, self.fails)
            # Another run changed it, and this one nothing: it is left.
            self.fails, self.count, self.held = 3, 0, "before"
            for file in (clean.SAVED_DEFINITION, clean.CHANGED_DEFINITION):
                (self.folder / file).unlink(missing_ok=True)
            untouched = run.Run("paflow", self.folder, {}, SETTINGS, True)
            with self.assertRaises(run.Stopped):
                run.scenarios.flow_update(untouched)
            self.held = tables.CHANGED_TEXT
            run.put_back(run.scenarios.flow_update, untouched)
            self.assertEqual(tables.CHANGED_TEXT, self.held)
            # Somebody else changed it: it is left, and the file is named.
            self.held = "newer"
            run.put_back(run.scenarios.flow_update, paflow)
            self.assertEqual("newer", self.held)
            self.assertIn(clean.SAVED_DEFINITION, said.call_args[0][0])

    def test_the_copy_of_a_run_that_went_wrong_is_not_removed(self):
        raw = self.folder / "flow_update"
        raw.mkdir()
        (raw / clean.SAVED_DEFINITION).write_text("{}")
        for steps in (None, '{"good": false}', "{"):
            if steps:
                (raw / "steps.json").write_text(steps)
            with self.assertRaises(SystemExit):
                run.record("flow_update", run.scenarios.flow_update, "paflow", self.folder, SETTINGS)
            self.assertTrue((raw / clean.SAVED_DEFINITION).exists())
        (raw / "steps.json").write_text('{"good": true}')
        self.assertTrue(run.finished(raw))

    def test_only_an_approved_step_after_a_checked_plan_may_change(self):
        seen = []

        def program(command, **_):
            seen.append((self.folder / addon.PERMIT).exists())
            (self.folder / f"{len(seen):03}-1.json").write_text("{}")
            plan = {"results": {"plan": {"target": {"name": self.name, "flow": self.planned}, "digest": "0"}}}
            return types.SimpleNamespace(returncode=0, stdout=json.dumps(plan), stderr="")

        change = ("flow", "disable", "{env}", "workflow:{flow}")
        with mock.patch.object(run.subprocess, "run", program), mock.patch("builtins.print"):
            self.name, self.planned = "paflow-01", SETTINGS.flow_id.upper()
            paflow = run.Run("paflow", self.folder, {}, SETTINGS, True)
            for more in (["--yes"], ["--dry-run"], [], ["--yes"], ["--dry-run"]):
                paflow(*change, *more)
            paflow("flow", "disable", "{env}", "workflow:{unknown}", "--yes")
            self.assertEqual([False, False, False, True, False, False], seen)
            # A step that should be refused gets no permit. The plan here ends as nothing was refused.
            with self.assertRaises(run.Stopped):
                paflow(*change, "--yes", expect=3)
            self.assertFalse(seen[-1])
            # The plan of another flow approves nothing, and neither does one with another name.
            for self.name, self.planned in (("paflow-01", STRANGER), ("Payroll", SETTINGS.flow_id)):
                with self.assertRaises(run.Stopped):
                    paflow(*change, "--dry-run")

    def test_an_administrators_step_gets_the_permit_of_its_own_command(self):
        permits = []

        def program(command, **_):
            permit = self.folder / addon.PERMIT
            permits.append(permit.read_text() if permit.exists() else None)
            (self.folder / f"{len(permits):03}-1.json").write_text("{}")
            plan = {"results": {"plan": {"target": {"name": "paflow-01", "flow": self.planned}, "digest": "0"}}}
            return types.SimpleNamespace(returncode=0, stdout=json.dumps(plan), stderr="")

        with mock.patch.object(run.subprocess, "run", program), mock.patch("builtins.print"):
            for command in ("disable", "delete"):
                for reference, planned, permit in (
                        ("workflow:{flow}", SETTINGS.flow_id, (command, "dataverse")),
                        ("service:{bare_flow}", SETTINGS.bare_flow_id, (f"admin {command}", "flow-service"))):
                    self.planned = planned
                    paflow = run.Run("paflow", self.folder, {}, SETTINGS, True)
                    change = ("admin", "flow", command, "{env}", reference)
                    paflow(*change, "--yes")
                    self.assertIsNone(permits[-1])
                    paflow(*change, "--dry-run")
                    self.assertIsNone(permits[-1])
                    # The plan of one command approves no other.
                    paflow("admin", "flow", {"disable": "delete", "delete": "disable"}[command], "{env}", reference, "--yes")
                    self.assertIsNone(permits[-1])
                    paflow(*change, "--yes")
                    self.assertEqual(addon.permit_text(*permit, ""), permits[-1])
                    self.planned = STRANGER
                    with self.assertRaises(run.Stopped):
                        paflow(*change, "--dry-run")

    def test_the_leak_check_takes_nothing_out_of_a_longer_word(self):
        made_up = clean.MADE_UP + "02"
        schema = next(iter(tables.DEFINITION["$schema"]))
        settings = tenant.read({f"PAFLOW_LIVE_{name}": value for name, value in
                                {**VARIABLES, "PRIVATE": "AlphaDefault"}.items()})
        for text, clear in [(f"Default-{made_up}", True), (f"/environments/Default-{made_up}", True), (schema, True),
                            (f"AlphaDefault-{made_up}", False), ("a" * 36 + schema, False), (schema + "a" * 40, False)]:
            self.assertEqual(clear, not list(clean.left({"x": text}, settings)), text)


class Sentences(unittest.TestCase):
    def test_a_list_that_was_always_empty_stops_and_is_a_drift(self):
        cleaner = clean.Cleaner(SETTINGS)
        cleaner.value([], ["canary"], "here")
        self.assertEqual(1, len(cleaner.problems))
        self.assertIn("here[]: text", list(drift.fields([], ["canary"], False, "here")))

    def test_only_words_of_paflow_and_a_status_are_kept(self):
        for text, good in [("answered HTTP 404: it is missing", True), ("answered 12:34", False), ("answered 217", False),
                           ("answered it+is", False), ("answered %41", False)]:
            cleaner = clean.Cleaner(SETTINGS)
            cleaner.kind_told(text, "here")
            self.assertEqual(good, not cleaner.problems, text)

    def test_rows_are_asked_for_by_id_and_nothing_else(self):
        # Put together here, because the lint reads this file too.
        one, two = ("-".join((start, "1111", "4222", "8333", "444444444444")) for start in ("a1b2c3d4", "b1b2c3d4"))
        cleaner = clean.Cleaner(SETTINGS)
        made = cleaner.kind_filter(f"workflowid eq {one} or workflowid eq {two}", "x")
        self.assertRegex(made, r"^workflowid eq [0-9a-f-]{36} or workflowid eq [0-9a-f-]{36}$")
        self.assertFalse(one in made or two in made)
        self.assertEqual([], cleaner.problems)
        cleaner.kind_filter(f"workflowid eq {one} or name eq 'x'", "x")
        self.assertEqual(1, len(cleaner.problems))

    def test_a_link_that_cannot_be_read_does_not_say_its_host(self):
        cleaner = clean.Cleaner(SETTINGS)
        cleaner.kind_link("https:" + "//[canary]/x", "here")
        self.assertNotIn("canary", str(cleaner.problems[0]))

    def test_a_drift_line_has_no_value_that_no_table_has(self):
        exchange = {"method": "GET", "host": FLOW, "target": LIST + "?api-version=canary&canary=1", "status": 200,
                    "requestHeaders": {"accept": "canary"}}
        self.assertNotIn("canary", drift.asked(exchange)[0])


class Setup(unittest.TestCase):
    def test_a_comparison_names_one_text(self):
        place = {"path": "$.properties.definition.actions.Note.inputs", "change": "changed"}
        self.assertTrue(scenarios.one_text([place]))
        for other in ([], [place, place], [{**place, "change": "added"}], [{**place, "path": place["path"] + ".x"}]):
            self.assertFalse(scenarios.one_text(other))

    def test_a_missing_variable_is_named_without_a_value(self):
        for name, value in [("TENANT_ID", "canary"), ("ENV_NAME", "Canar"), ("ORG_HOST", "canary.example"), ("PRIVATE", "")]:
            changed = {f"PAFLOW_LIVE_{key}": item for key, item in {**VARIABLES, name: value}.items()}
            with self.assertRaises(SystemExit) as ended:
                tenant.read(changed)
            self.assertIn(f"PAFLOW_LIVE_{name}", ended.exception.code)
            self.assertNotIn("anar", ended.exception.code)

    def test_every_scenario_is_recorded(self):
        there = {path.stem for path in clean.RECORDINGS.glob("*.json") if not path.stem.startswith("synthetic")}
        self.assertEqual(set(scenarios.ALL), there)

    def test_every_scenario_has_its_commands_in_the_tables(self):
        for name, scenario in scenarios.ALL.items():
            self.assertIsInstance(scenario.writes, bool)
            said = []
            scenario(lambda *args, expect=0, shows=None: said.append(args))
            for args in said:
                self.assertTrue(any(args[:len(start)] == start for start in tables.OUTPUT), f"{name}: {args}")


if __name__ == "__main__":
    unittest.main()
