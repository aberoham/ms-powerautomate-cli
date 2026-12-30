"""mitmproxy addon: writes each exchange with a service of Power Automate as one JSON file.

No token is ever written. `run.py` lets the proxy open the connections to these services alone, so what goes to
the identity platform passes through unread. Of a request, a few harmless headers are kept. The names
of `Authorization` and of the cookies are left out too. A record that still holds the token of its request is not
written at all. Lists are made shorter before `paflow` sees them: see `Recorder.shorten`. The files hold the tenant's data all the same: `clean.py` makes the public form.
"""

import base64
import json
import os
import re
import urllib.parse
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import clean

SERVICES = r"(?:" + clean.CONTENT_HOST + r"|api\.flow\.microsoft\.com|api\.powerplatform\.com|[a-z0-9-]+(?:\.api)?\.crm\d*\.dynamics\.com)"
# Stands beside the recording while a step may change something, once.
PERMIT = "may-change"
# The one definition that such a step may send.
CONTENT = "may-send"
REQUEST_HEADERS = ["accept", "content-type", "if-match", "odata-maxversion", "odata-version", "prefer"]
RESPONSE_HEADERS = ["content-type", "retry-after", "www-authenticate", "x-ms-request-id", "x-ms-service-request-id",
                    "x-ms-correlation-id", "x-ms-correlation-request-id", "req_id", "traceparent"]
SECRET_HEADERS = {"authorization", "proxy-authorization", "cookie", "set-cookie"}
SECRET_NAMES = re.compile(r"(?i)(?:(?:access|refresh|id|sas)_?)?token|(?:client_?)?secret|password|pfx|(?:x-)?api-?key|"
                          r"x-functions-key|ocp-apim-subscription-key|authorization")
SECRETS = [re.compile(r"((?:[?&]|%3f|%26)(?:sig|code|access_token|client_secret)(?:=|%3d))[^&\"'\s\\]+", re.I),
           re.compile(r"()eyJ[\w-]{10,}(?:\.[\w-]*)+"),
           re.compile(r"(AccountKey=|SharedAccessSignature=?)[^;&\"'\s\\]+", re.I)]
# Where signing in goes. The proxy lets it through unread, and nothing else.
IDENTITY = "login.microsoftonline.com"
GONE = "left-out"


def hide(value):
    """The value without what looks like a secret."""
    if isinstance(value, str):
        for secret in SECRETS:
            value = secret.sub(lambda found: found[1] + GONE, value)
        # JSON in a string has names too.
        if value.lstrip()[:1] in ("{", "["):
            try:
                inner = json.loads(value)
            except ValueError:
                return value
            if hide(inner) != inner:
                return json.dumps(hide(inner))
        return value
    if isinstance(value, list):
        return [hide(item) for item in value]
    if isinstance(value, dict):
        return {name: GONE if isinstance(item, (str, list, dict)) and SECRET_NAMES.fullmatch(name) else hide(item)
                for name, item in value.items()}
    return value


def body(content):
    if not content:
        return None
    try:
        return {"json": hide(json.loads(content))}
    except ValueError:
        # A web page or a file: only that it was there.
        return {"notJson": len(content)}


def headers(found, kept):
    """The values of the headers in `kept`, and the names of all others but the secret ones."""
    names = {name.lower() for name in found.keys()} - SECRET_HEADERS
    # `paflow` reads each `WWW-Authenticate`, and of the others the first.
    def several(name):
        every = found.get_all(name) if hasattr(found, "get_all") else [found[name]]
        return every if name == "www-authenticate" else every[:1]

    return ({name: hide(", ".join(several(name))) for name in kept if name in names}, sorted(names - set(kept)))


def spellings(secret):
    """The secret as it is, percent-encoded, and in base64 wherever it starts in a longer text."""
    yield secret
    yield urllib.parse.quote(secret, safe="")
    for before in range(3):
        code = base64.b64encode(b"\0" * before + secret.encode()).decode()
        inside = code[(0, 2, 3)[before]:(len(secret.encode()) + before) * 8 // 6]
        yield inside
        yield inside.replace("+", "-").replace("/", "_")


def secrets(flow):
    """The token and the cookies of one exchange."""
    yield flow.request.headers.get("authorization", "").partition(" ")[2]
    for name, found in (("cookie", flow.request.headers), ("set-cookie", flow.response.headers)):
        several = getattr(found, "get_all", lambda name: [found.get(name, "")])
        for line in several(name):
            for part in line.split(";"):
                attribute, _, value = part.strip().partition("=")
                # The host itself is no secret, and neither is the organisation, which Dataverse sets as a cookie.
                if attribute.lower() not in ("domain", "path", "expires", "max-age", "samesite", "orgid"):
                    yield value


def repeats(text, secret):
    """Whether the text holds the secret, in any encoding that `clean.py` knows."""
    return any(form in text for form in spellings(secret)) or any(secret in layer for layer in clean.layers(text))


def kind(row):
    """What tells one kind of row from another: its fields, and a few words of the service."""
    inner = row.get("properties") if isinstance(row.get("properties"), dict) else {}
    words = {name: str(value) for source in (row, inner) for name, value in source.items()
             if name in ("type", "state", "statecode", "category", "environmentSku", "stateCode")}
    return json.dumps([sorted(row), sorted(inner), words], sort_keys=True)


def exactly(text):
    """JSON in one spelling. In Python `True == 1`, and of two fields of one name the last wins: here neither passes."""
    def fields(pairs):
        if len({name for name, _ in pairs}) < len(pairs):
            raise ValueError("two fields of one name")
        return {"object": dict(pairs)}

    # A number with a fraction stays the text that it was, because rounding would hide a difference. No object looks like one:
    # each is inside another.
    return json.dumps(json.loads(text, object_pairs_hook=fields, parse_float=lambda text: {"fraction": text}), sort_keys=True)


def permit_text(command, service, version, wanted=""):
    """Each service has one of the two flows of the variables, so this names one change of one flow, and of the version
    that the plan was made from, where there is one. `wanted` is the text or the connection that it is to get."""
    return f"{command} {service} {version} {wanted}"


class Recorder:
    def __init__(self, out, writes, ours="", runs=""):
        self.out, self.writes, self.count = Path(out), writes, 0
        # The id of the environment made for tests.
        self.environment, self.kinds = ours.lower(), {}
        # The id of the flow whose runs are recorded.
        self.runs = runs

    def running(self):
        """`run.py` waits for this, so that no command runs without the rules above."""
        (self.out / "ready").write_text("")

    def made_for_tests(self, row):
        inner = row.get("properties") if isinstance(row.get("properties"), dict) else {}
        names = [row.get("name"), row.get("displayName"), row.get("friendlyname"), row.get("connectionreferencedisplayname"), row.get("displayname"), inner.get("displayName")]
        ours = {os.environ.get(f"PAFLOW_LIVE_{name}", "").strip().lower() for name in ("FIRST_CONNECTION", "SECOND_CONNECTION")} - {""}
        if str(row.get("name")).lower() in ours:
            return True
        own = self.environment and self.environment in (str(row.get("id")).lower(), str(row.get("name")).lower())
        return bool(own) or any(isinstance(name, str) and name.startswith("paflow-") for name in names)

    def shorten(self, flow, step):
        """Leaves one row of each kind in a list, and what was made for tests. So neither the recording nor what
        `paflow` prints says how many there are in the tenant."""
        try:
            answer = json.loads(flow.response.content)
            rows = answer["value"]
        except (ValueError, KeyError, TypeError):
            return
        if not isinstance(rows, list) or not all(isinstance(row, dict) for row in rows):
            return
        # Another filter is another list. Another page is not.
        path, _, query = flow.request.path.partition("?")
        # Whatever is below this flow was made for tests, and nothing of it is in another list.
        if self.runs and re.search(f"/flows/{re.escape(self.runs)}/", path, re.I):
            return
        # Who has a flow is the point of these, and `paflow` asks for one flow, for people by their ids, or for one type of
        # component by its name.
        if re.search(r"/flows/[^/]+/permissions$|/(systemusers|teams|solutioncomponentdefinitions)$", path, re.I):
            return
        # What uses one variable, and the value of one. `run.py` lets nothing change that others use.
        if "/RetrieveDependentComponents(" in urllib.parse.unquote(path) or "$filter=_environmentvariabledefinitionid_value eq " in urllib.parse.unquote_plus(query):
            return
        asked = sorted(pair for pair in query.split("&") if "token" not in pair.partition("=")[0].lower())
        seen = self.kinds.setdefault((step, path, *asked), set())
        kept = []
        for row in rows:
            if self.made_for_tests(row) or kind(row) not in seen:
                seen.add(kind(row))
                kept.append(row)
        if len(kept) < len(rows):
            answer["value"] = kept
            flow.response.content = json.dumps(answer).encode()

    def ours(self, flow):
        return re.fullmatch(SERVICES, flow.request.pretty_host, re.I)

    def http_connect(self, flow):
        """No connection to any other host, read or not."""
        known = self.ours(flow) or flow.request.pretty_host.lower() == IDENTITY
        # On another port the proxy would let it through unread.
        if not known or flow.request.port != 443:
            flow.kill()
            (self.out / "refused").write_text("a connection to another host or port\n")

    def error(self, flow):
        """A request without an answer. A recording could not say that it took place."""
        if self.ours(flow) and not (self.out / "refused").exists():
            (self.out / "refused").write_text("nothing, but a request had no answer: record it again\n")

    def known_change(self, flow):
        """The one of CHANGES that this is, on the host, in the environment and for the flow that the variables name."""
        def named(name):
            return os.environ.get(f"PAFLOW_LIVE_{name}", "").strip().lower()

        # The header `Host` is only what the request says of itself.
        if flow.request.host.lower() != flow.request.pretty_host.lower():
            return None
        if not all(map(named, ("ORG_HOST", "FLOW_ID", "TENANT_ID", "BARE_FLOW_ID"))):
            return None

        # The flow without a row is in the default environment, which is named after the tenant.
        places = {"dataverse": (named("ORG_HOST"), [named("FLOW_ID")]),
                  "flow-service": (clean.tables.HOSTS["flow-service"],
                                   [f"default-{named('TENANT_ID')}", named("BARE_FLOW_ID"), named("RUN_ID")])}
        path = urllib.parse.unquote(flow.request.path.partition("?")[0]).lower()
        for change in clean.tables.CHANGES:
            host, ids = places[change.service]
            if change.command == "set":
                ids = [named("VARIABLE_VALUE_ID")]
            if change.command == "bind":
                ids = [named("REFERENCE_ID")]
            if change.has_row:
                # The flow service shares a flow by its own id alone.
                ids = [named("ENV_ID"), named("FLOW_SERVICE_ID")]
            if (change.method, host) != (flow.request.method, flow.request.pretty_host.lower()):
                continue
            if not all(ids):
                # Without a run that is named, none is cancelled.
                ids = [one or "nothing" for one in ids]
            wanted = change.path.lower().replace("{id}", "{}").replace("{run}", "{}").format(*ids)
            # Turning on and turning off differ by the body alone.
            if path == wanted and self.as_known(change, flow.request):
                return change
        return None

    def as_known(self, change, request):
        """The body that the change has, and one version where it is for one."""
        tag = request.headers.get("if-match", "")
        if not (re.fullmatch(r'W/"[0-9]+"', tag) if change.guarded else tag == ""):
            return False
        if change.sends is None:
            return not request.content
        try:
            sent = json.loads(request.content)
            if change.sends == clean.tables.THE_DEFINITION:
                exactly(request.content)
                permitted = (self.out / CONTENT).read_text()
                if change.guarded:
                    return set(sent) == {"clientdata"} and exactly(sent["clientdata"]) == exactly(permitted)
                # The flow service gets the definition and the connections, and nothing else of the file.
                file = json.loads(permitted)
                known = {"properties": {name: file[name] for name in ("definition", "connectionReferences")}}
                return exactly(request.content) == exactly(json.dumps(known))
            # In one spelling, and for this person or these connections alone.
            known = json.dumps(change.sends)
            for stands_for, name in zip((clean.tables.THE_PERSON, *clean.tables.THE_CONNECTIONS), ("USER_ID", "FIRST_CONNECTION", "SECOND_CONNECTION")):
                known = known.replace(stands_for, os.environ.get(f"PAFLOW_LIVE_{name}", "").strip().lower() or "nobody")
            return exactly(request.content) == exactly(known)
        except (KeyError, OSError, TypeError, ValueError):
            return False

    def permitted(self, flow):
        """One change in a step that approves one. `run.py` writes to a file which, and that change takes it."""
        change = self.writes and self.known_change(flow)
        permit = self.out / PERMIT
        if not change or not permit.exists():
            return False
        version = flow.request.headers.get("if-match", "")
        wanted = "".join(json.loads(flow.request.content).values()) if change.command in ("set", "bind") else ""
        if permit.read_text() != permit_text(change.command, change.service, version, wanted):
            return False
        permit.unlink()
        return True

    def request(self, flow):
        """A scenario that only reads cannot send anything else, whatever `paflow` does."""
        if not self.ours(flow) or (flow.request.method != "GET" and not self.permitted(flow)):
            # First: whatever fails after this, nothing is sent.
            flow.kill()
            (self.out / "refused").write_text("a request that is not a GET or a known change to what was made for tests, or not to a service\n")

    def response(self, flow):
        if not self.ours(flow):
            return
        self.count += 1
        step = (self.out / "step").read_text().strip()
        self.shorten(flow, step)
        sent, sent_names = headers(flow.request.headers, REQUEST_HEADERS)
        got, got_names = headers(flow.response.headers, RESPONSE_HEADERS)
        text = json.dumps({
            "method": flow.request.method,
            "host": flow.request.pretty_host,
            "target": hide(flow.request.path),
            "requestHeaders": sent,
            "otherRequestHeaders": sent_names,
            "request": body(flow.request.content),
            "status": flow.response.status_code,
            "headers": got,
            "otherHeaders": got_names,
            "response": body(flow.response.content),
        }, indent=1)
        # What was hidden in `text` counts too.
        text_as_sent = text + flow.request.path + (flow.response.content or b"").decode("utf-8", "replace")
        if any(repeats(text_as_sent, secret) for secret in secrets(flow) if len(secret) >= 8):
            (self.out / "refused").write_text("an answer that repeats a token or a cookie\n")
            return
        (self.out / f"{step}-{self.count:05}.json").write_text(text)


if "PAFLOW_LIVE_RAW" in os.environ:
    addons = [Recorder(os.environ["PAFLOW_LIVE_RAW"], os.environ.get("PAFLOW_LIVE_MAY_WRITE") == "yes",
                       os.environ.get("PAFLOW_LIVE_ENV_ID", ""), os.environ.get("PAFLOW_LIVE_RUN_FLOW_ID", ""))]
