#!/usr/bin/env python3
"""Turns captures of `run.py` into the public form, tests/recordings/<scenario>.json.

    python3 tests/live/clean.py [--from NAME] [--show] [SCENARIO ...]

It works by an allow-list, `tables.py`. A value is written only when its place is in a table, and then in the way
that the table says: as a made-up one, the same one everywhere in the recording, or as one of a few known words.
Anything else stops the scenario, and nothing is written for it. The report says where, and not what.
`--show` adds the names of unknown fields and unknown words. They can be the tenant's: keep that in your terminal.

At the end the result is searched for every value of the tenant that is known, in several encodings.
"""

import argparse
import base64
import datetime
import functools
import html
import json
import re
import sys
import unicodedata
import urllib.parse
import uuid
from pathlib import Path

import tables
import tenant

ROOT = Path(__file__).resolve().parents[2]
LIVE = ROOT / "target/live"
RECORDINGS = ROOT / "tests/recordings"

GUID = re.compile(r"(?<![0-9a-fA-F])[0-9a-fA-F]{8}-(?:[0-9a-fA-F]{4}-){3}[0-9a-fA-F]{12}(?![0-9a-fA-F])")
BARE_GUID = re.compile(r"(?<![0-9a-zA-Z])[0-9a-fA-F]{32}(?![0-9a-zA-Z])")
TIME = re.compile(r"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(\.\d+)?(Z|[+-]\d\d:\d\d)?")
MADE_UP = "00000000-0000-4000-8000-0000000000"
UNKNOWN = f"{MADE_UP}ff"
SAVED = "(saved copy)"
# Where `run.py` has a content saved: `{out}`.
SAVED_CONTENT = "saved.out"
# `{saved}` and `{changed}`.
SAVED_DEFINITION, CHANGED_DEFINITION = "saved.json", "changed.json"
# When a definition was read, which is another time in each playback.
READ_AT = "(when it was read)"
# Serves what went into an action and what came out. It holds the id of its environment.
CONTENT_HOST = r"(?:default)?[0-9a-f]{30}\.[0-9a-f]{2}\.environment\.api\.powerplatformusercontent\.com"
SAVED_COPY = re.compile(r"/[^\n]*/backups/[0-9]{8}T[0-9]{6}Z-[0-9a-f]{12}\.json")
SAVED_NOTE = "note: what is stored of it was saved to "
NOBODY = "00000000-0000-0000-0000-000000000000"
# The ends of made-up ids. Each has a letter, so that it has a small and a capital form.
ENDS = [f"{number:02x}" for number in range(0x40, 0xff) if not f"{number:02x}".isdigit()]
REGIONS = ["crm", *(f"crm{number}" for number in (4, 2, 3, 5, 6, 7, 8, 11, 12, 14, 15, 16, 17, 19, 20, 21, 22))]
# What `tests/support/world.rs` is set up with.
ENVIRONMENT_NAME = "Contoso Dev"
FLOW_NAME = "Contoso Flow"
SOLUTION_NAME = "Contoso Solution"
VARIABLE_NAME = "contoso_greeting"
REFERENCE_NAME = "contoso_reference"
ACCOUNT = "alex@contoso.example"
# Text that is made up, and is taken out before the search for what is left.
STAND_INS = re.compile("|".join([
    re.escape(tables.CHANGED_TEXT),
    r"(?:(?<![\w+/=-])Default-|(?<=/)Default-)?" + re.escape(MADE_UP) + "[0-9a-f]{2}", re.escape(MADE_UP.replace("-", "")) + "[0-9a-f]{2}",
    r"(?:default)?" + re.escape(MADE_UP.replace("-", "")) + r"\.[0-9a-f]{2}\.environment\.api\.powerplatformusercontent\.com",
    re.escape(ENVIRONMENT_NAME), re.escape(FLOW_NAME), re.escape(SOLUTION_NAME), re.escape(VARIABLE_NAME), re.escape(REFERENCE_NAME), re.escape(ACCOUNT), r"person\d+@contoso\.example",
    r"contoso(?:\.api)?\.crm\d*\.dynamics\.com", r"service-\d+\.contoso\.example", r"made-up-token-\d+", r"08580{22}\d{3}CU01",
    # What stands between the ids in the path of something below a flow.
    r"/(?:runs|actions|triggers|histories|repetitions|scopeRepetitions)(?=/)",
    r"Made-up name \d+", r"A message of the service, number \d+\."]), re.I)


class Unrecognised(Exception):
    """`shown` can hold the tenant's data. The message does not."""

    def __init__(self, at, what, shown=None):
        super().__init__(f"{at}: {what}")
        self.shown = shown


@functools.cache
def vocabulary():
    """The words of the program's own source, which is public. Its messages are made of them."""
    text = "\n".join(path.read_text(encoding="utf-8") for path in sorted((ROOT / "src").rglob("*.rs")))
    return frozenset(re.findall(r"[A-Za-z]+", text))


def service_of(host):
    for service, fixed in tables.HOSTS.items():
        if host == fixed:
            return service
    if re.fullmatch(CONTENT_HOST, host):
        return "run-content"
    return "dataverse" if re.fullmatch(r"[a-z0-9-]+(\.api)?\.crm\d*\.dynamics\.com", host) else None


def route_of(host, path):
    """The route and the identifiers in the path, or None."""
    segments = path.split("/")
    for route in tables.ROUTES:
        parts = route.path.split("/")
        if route.service == service_of(host) and len(parts) == len(segments) and all(
                id_in(part, segment) is not None or part == segment for part, segment in zip(parts, segments)):
            return route
    return None


def id_in(part, segment):
    """What stands in `segment` where `part` of a route has `{id}`, as in `workflows({id})`."""
    before, mark, after = part.partition("{id}")
    if not mark and part in ("{run}", "{step}", "{round}"):
        return segment or None
    found = mark and re.fullmatch(f"{re.escape(before)}([^()]+){re.escape(after)}", segment)
    return found[1] if found else None


class Cleaner:
    def __init__(self, settings):
        self.ids = {settings.client_id: "01", settings.tenant_id: "02", settings.user_id: "11", settings.org_id: "21",
                    settings.env_id: "31", settings.flow_service_id: "36", settings.flow_id: "32", settings.bare_flow_id: "33",
                    settings.run_flow_id: "34", settings.bound_flow_id: "35", settings.application_id: "13",
                    settings.variable_id: "37", settings.variable_value_id: "38", settings.reference_id: "39",
                    str(uuid.UUID(settings.first_connection)): "3a", str(uuid.UUID(settings.second_connection)): "3b"}
        self.hosts = {settings.org_host: "crm"}
        self.numbers = {}
        # Each value that was replaced, folded, and what stands for it.
        self.replaced = {}
        self.problems = []
        # The parts of sentences that are not replaced values, with their places.
        self.sentences = []
        self.kind_run(settings.run_id, "")
        for real, new in ((settings.env_name, ENVIRONMENT_NAME), (settings.flow_name, FLOW_NAME), (settings.solution_name, SOLUTION_NAME),
                          (settings.variable_name, VARIABLE_NAME), (settings.reference_name, REFERENCE_NAME),
                          (settings.account, ACCOUNT)):
            self.note(real, new)
        # Public, so it stands for itself.
        self.note(tables.CHANGED_TEXT, tables.CHANGED_TEXT)

    def note(self, real, new):
        self.replaced[real.casefold()] = new
        return new

    def number(self, kind, text):
        known = self.numbers.setdefault(kind, {})
        return known.setdefault(text, len(known) + 1)

    def stop(self, at, what, shown=None):
        """Goes on, so that one run finds every place."""
        self.problems.append(Unrecognised(at, what, shown))

    # The walk.

    def times(self, texts):
        """Gives the times their numbers in their own order, because `paflow` sorts by them."""
        known = {text for text in texts if TIME.fullmatch(text) and text[-1] == "Z"}
        for text in sorted(known, key=lambda text: (text[:19], text[20:-1].ljust(20, "0"))):
            self.number("time", text)

    def value(self, table, value, at):
        if value is None:
            return None
        if table is tables.DEFINITION and value == tables.RUN_FLOW:
            return {}
        if table == "left out":
            return {}
        if table == "id or nothing":
            table = "id" if value else {""}
        if table == "inputs":
            waits = isinstance(value, dict) and set(value) == {"interval"}
            table = "name" if isinstance(value, str) else tables.WAIT_INPUTS if waits else tables.API_INPUTS
        if isinstance(table, dict):
            if not isinstance(value, dict):
                return self.stop(at, "not an object")
            return self.object(table, value, at)
        if isinstance(table, list):
            if not isinstance(value, list):
                return self.stop(at, "not a list")
            if value and not table:
                return self.stop(at, "a list that was always empty")
            return [self.value(table[0], item, f"{at}[{number}]") for number, item in enumerate(value)]
        if isinstance(table, tables.Nested):
            try:
                inner = json.loads(value)
            except (TypeError, ValueError):
                return self.stop(at, "not JSON in a string")
            return json.dumps(self.value(table.table, inner, f"{at}(JSON)"), ensure_ascii=False)
        if isinstance(table, (set, frozenset)):
            if not isinstance(value, str) or value not in table:
                return self.stop(at, "a word that its table does not have", value)
            return value
        if table in ("flag", "number", "amount", "size"):
            if type(value) is not (bool if table == "flag" else int):
                return self.stop(at, f"not a {table}")
            # Only the size of a content of `run-flow.json` says nothing of what a person sent.
            return 1 if table == "amount" or table == "size" and value not in tables.SIZES else value
        if table == "duration":
            return value if type(value) is int else self.stop(at, "not a duration")
        if not isinstance(value, str):
            return self.stop(at, "not text")
        if value == "":
            return ""
        return getattr(self, "kind_" + table.replace(" ", "_"))(value, at)

    def object(self, table, value, at):
        made = {}
        for number, (name, item) in enumerate(value.items(), 1):
            if name in table and name != "*":
                made[name] = self.value(table[name], item, f"{at}.{name}")
            elif "*" in table:
                key = self.kind_name(name, at)
                if key in made:
                    self.stop(at, "two names that differ only in small and capital letters")
                made[key] = self.value(table["*"], item, f"{at}.{key}")
            else:
                self.stop(at, f"field {number} of {len(value)} is not in its table", name)
        if made.get("duration_ms") is not None:
            ends = [datetime.datetime.fromisoformat(made[name]) for name in ("started_at", "ended_at")]
            made["duration_ms"] = (ends[1] - ends[0]) // datetime.timedelta(milliseconds=1)
        return made

    # The kinds. Each gets text that is not empty.

    def kind_id(self, text, at):
        if text == "SYSTEM":
            return text
        start = "Default-" if text.startswith("Default-") else ""
        found = text[len(start):]
        bare = BARE_GUID.fullmatch(found)
        if bare:
            found = str(uuid.UUID(found))
        if not GUID.fullmatch(found):
            return self.stop(at, "not an id in a known form")
        small = found.lower()
        if small in (NOBODY, UNKNOWN):
            return text
        if small not in self.ids:
            free = [end for end in ENDS if end not in self.ids.values()]
            if not free:
                return self.stop(at, "more ids than one recording can hold: split the scenario")
            self.ids[small] = free[0]
        new = MADE_UP + self.ids[small]
        self.note(small, new)
        self.note(f"Default-{small}", f"Default-{new}")
        if bare:
            new = new.replace("-", "")
        return start + (new.upper() if found != small else new)

    def kind_request_id(self, text, at):
        """Any form. It is one whole value here, and an id in the output."""
        if text.casefold() in self.replaced:
            return self.replaced[text.casefold()]
        new = self.kind_id(str(uuid.uuid5(uuid.NAMESPACE_OID, text)), at)
        return new and self.note(text, new)

    def kind_name(self, text, at):
        if text.casefold() not in self.replaced:
            self.note(text, f"Made-up name {self.number('name', text.casefold())}")
        return self.replaced[text.casefold()]

    def kind_connection(self, text, at):
        """The id of a connection, alone or below its connector."""
        found = re.fullmatch(r"(/providers/Microsoft\.PowerApps/apis/(\w+)/connections/)?([0-9a-f]{32})", text)
        if not found or found[2] and found[2] not in tables.APIS:
            return self.stop(at, "an id of a connection that is not known")
        made = self.kind_id(found[3], at)
        return made and (found[1] or "") + made

    def kind_icon(self, text, at):
        """A picture on Microsoft's own host. The path has numbers of versions."""
        known = re.match(r"https:/{2}static\.powerapps\.com/resource/", text)
        return self.note(text, "https://static.contoso.example/icon.png") if known else self.stop(at, "a picture from elsewhere")

    def kind_environment(self, text, at):
        before, mark, one = text.partition("/providers/Microsoft.PowerApps/environments/")
        made = self.kind_id(one, at) if mark and not before else self.stop(at, "not an environment")
        return made and mark + made

    def kind_permission(self, text, at):
        flow, mark, one = text.partition("/permissions/")
        made = mark and self.kind_resource(flow, at)
        return self.stop(at, "not a permission of a flow") if not made else made + mark + (self.kind_id(one, at) or "")

    def kind_target_row(self, text, at):
        """The row that a function of Dataverse is about, as JSON."""
        found = re.fullmatch(r'\{"@odata\.id":"workflows\(([^()]+)\)"\}', text)
        made = self.kind_id(found[1], at) if found else self.stop(at, "not one flow")
        return made and '{"@odata.id":"workflows(' + made + ')"}'

    def kind_setting(self, text, at):
        """The value of a variable. One such as `no` is a word of every sentence, so it is replaced only here."""
        if text in tables.VALUE_TEXTS:
            return text
        return self.kind_name(text, at) if len(text) > 3 else f"value {self.number('setting', text)}"

    def kind_run(self, text, at):
        """The id of a run, which the service also takes for what the run is tracked by."""
        if text == UNKNOWN:
            return text
        if text.casefold() in self.replaced:
            return self.replaced[text.casefold()]
        if not tenant.RUN.fullmatch(text):
            return self.stop(at, "not the id of a run in a known form")
        return self.note(text, f"0858{self.number('run', text):025}CU01")

    def kind_step(self, text, at):
        """An action or a trigger: as it is when the public flow has it, or when no flow does."""
        return text if text in tables.STEPS or text == "nothing" else self.stop(at, "a step that is not in run-flow.json", text)

    def kind_round(self, text, at):
        return text if re.fullmatch(r"\d{6}(-\d{6})*", text) else self.stop(at, "not the number of a round")

    def kind_message(self, text, at):
        return self.note(text, f"A message of the service, number {self.number('message', text)}.")

    def kind_address(self, text, at):
        if text.casefold() in self.replaced:
            return self.replaced[text.casefold()]
        if not tenant.ADDRESS.fullmatch(text):
            return self.stop(at, "not an address")
        return self.note(text, f"person{self.number('address', text.casefold())}@contoso.example")

    def kind_region(self, text, at):
        return self.note(text, f"region-{self.number('region', text)}")

    def kind_version(self, text, at):
        if not re.fullmatch(r"[\d.]+", text):
            return self.stop(at, "not a version")
        return "9.2.0.0"

    def kind_digits(self, text, at):
        return text if re.fullmatch(r"\d{1,5}", text) else self.stop(at, "not a number")

    def kind_time(self, text, at):
        found = TIME.fullmatch(text)
        if not found:
            return self.stop(at, "not a time in a known form")
        if re.fullmatch(r"0001-01-01T00:00:00(\.0+)?Z?", text):
            # "Never", and the same in every tenant.
            return text
        number = self.number("time", text)
        fraction = "." + "0" * (len(found[1]) - 1) if found[1] else ""
        return self.note(text, f"2026-01-01T{number // 3600:02}:{number // 60 % 60:02}:{number % 60:02}{fraction}"
                               f"{'Z' if found[2] == 'Z' else '+00:00' if found[2] else ''}")

    def kind_media_type(self, text, at):
        known = {"application/json", "charset=utf-8", "odata.metadata=minimal", "odata.metadata=none", "odata.streaming=true",
                 "ieee754compatible=false", "text/html", "text/plain", "application/problem+json"}
        parts = [part.strip().lower() for part in text.split(";")]
        return "; ".join(parts) if set(parts) <= known else self.stop(at, "a media type that is not known")

    def kind_challenge(self, text, at):
        """Its addresses name the tenant. Only whether it asks for claims matters to `paflow`."""
        if not text.lower().startswith("bearer"):
            return self.stop(at, "a challenge of another kind")
        claims = re.search(r"(?i)\bclaims=|insufficient_claims", text)
        return 'Bearer error="insufficient_claims", claims="e30="' if claims else "Bearer"

    def host(self, host, at):
        """A host of a service as itself, and an organisation as Contoso."""
        service = service_of(host)
        if service is None:
            return self.stop(at, "a host that is not known")
        if service == "run-content":
            start, end = host.split(".")[:2]
            named = "default" if start.startswith("default") else ""
            made = self.kind_id(start[len(named):] + end, at)
            return made and self.note(host, f"{named}{made[:-2]}.{made[-2:]}." + host.split(".", 2)[2])
        if service != "dataverse":
            return host
        plain = host.replace(".api.", ".")
        if plain not in self.hosts:
            free = [region for region in REGIONS if region not in self.hosts.values()]
            if not free:
                return self.stop(at, "more organisations than one recording can hold")
            self.hosts[plain] = free[0]
        region = self.hosts[plain]
        self.note(plain, f"contoso.{region}.dynamics.com")
        api = plain.replace(".", ".api.", 1)
        self.note(api, f"contoso.api.{region}.dynamics.com")
        return self.replaced[host]

    def kind_organisation(self, text, at):
        """`https://<host>`, with or without a slash, or the host alone."""
        found = re.fullmatch(r"(https://)?([^/]+)(/?)", text)
        if not found or service_of(found[2].lower()) != "dataverse":
            return self.stop(at, "not the address of an organisation")
        host = self.host(found[2].lower(), at)
        return host and (found[1] or "") + host + found[3]

    def kind_endpoint(self, text, at):
        """The address of a regional service, which `paflow` does not use."""
        if not re.fullmatch(r"https:/{2}[\w.-]+(:443)?/?", text):
            return self.stop(at, "not the bare address of a service")
        host = urllib.parse.urlsplit(text).hostname
        new = f"service-{self.number('endpoint', host)}.contoso.example"
        self.note(host, new)
        return f"https://{new}{'/' if text.endswith('/') else ''}"

    def kind_context(self, text, at):
        found = re.fullmatch(r"https://([^/]+)(/api/data/v9\.\d/\$metadata#)(.+)", text)
        if not found or found[3] not in tables.CONTEXTS:
            return self.stop(at, "an annotation that is not known")
        host = self.host(found[1].lower(), at)
        return host and f"https://{host}{found[2]}{found[3]}"

    def kind_resource(self, text, at):
        """`/providers/<type>/<id>`, `/flows/<id>` below it, and what is below that."""
        found = re.fullmatch(r"(/providers/Microsoft\.ProcessSimple/environments/[^/]+/flows/[^/]+)"
                             r"/(runs|triggers)/([^/]+)(?:/(actions|histories)/([^/]+)(?:/(repetitions|scopeRepetitions)/([^/]+))?)?", text)
        if found:
            kinds = {"runs": self.kind_run, "triggers": self.kind_step, "actions": self.kind_step, "histories": self.kind_run,
                     "repetitions": self.kind_round, "scopeRepetitions": self.kind_round}
            parts = [self.kind_resource(found[1], at)]
            for name, one in zip(found.groups()[1::2], found.groups()[2::2]):
                if name:
                    parts += [name, kinds[name](urllib.parse.unquote(one), at)]
            return None if None in parts else "/".join(parts)
        found = re.fullmatch(r"/providers/Microsoft\.ProcessSimple/environments/([^/]+)(?:/flows/([^/]+))?", text)
        if not found:
            return self.stop(at, "a path that is not known")
        new = [self.kind_id(one, at) for one in found.groups() if one]
        if None in new:
            return None
        return "/providers/Microsoft.ProcessSimple/environments/" + "/flows/".join(new)

    def kind_trigger(self, text, at):
        """The address that starts a flow. It can hold a signature."""
        host = f"service-{self.number('endpoint', text)}.contoso.example"
        return self.note(text, f"https://{host}/start")

    def kind_content(self, text, at):
        """The signed address of one content. The request that follows it gets the same number."""
        found = re.fullmatch(rf"https://({CONTENT_HOST})(?::443)?/.+", text)
        host = self.host(found[1], at) if found else self.stop(at, "an address that is not one of a content")
        return host and self.note(text, f"https://{host}/contents/{self.number('content', text)}")

    def kind_out(self, text, at):
        """Where a content or a definition was saved: a path of this computer."""
        return SAVED if text.endswith(tuple(f"/{name}" for name in (SAVED_CONTENT, SAVED_DEFINITION, CHANGED_DEFINITION))) else self.stop(at, "not the path that run.py gave")

    def kind_never(self, text, at):
        return self.stop(at, "a value where there was never one")

    def kind_read_at(self, text, at):
        return READ_AT if TIME.fullmatch(text) else self.stop(at, "not a time in a known form")

    def kind_place(self, text, at):
        """The one place in a definition that `flow_update` changes, as `paflow` writes it with the made-up name."""
        if text == "$.lastModifiedTime":
            return text
        found = re.fullmatch(r"(\$(?:\.properties)?\.definition\.actions)(?:\.(\w+)|\['([^'\\]+)'\])\.inputs", text)
        made = self.kind_name(found[2] or found[3], at) if found else self.stop(at, "a place that is not known")
        return made and f"{found[1]}['{made}'].inputs"

    def kind_reference(self, text, at):
        """`service:<id>`, as `paflow` prints it."""
        kind, _, one = text.partition(":")
        if kind not in ("service", "workflow"):
            return self.stop(at, "a reference that is not known")
        new = self.kind_id(one, at)
        return new and f"{kind}:{new}"

    def kind_etag(self, text, at):
        if not re.fullmatch(r'W/"[0-9a-f-]+"', text):
            return self.stop(at, "an ETag in a form that is not known")
        return f'W/"{self.number("etag", text)}"'

    def kind_saved(self, text, at):
        """Where a copy was saved: a path of this computer."""
        return SAVED if SAVED_COPY.fullmatch(text) else self.stop(at, "not the path of a saved copy")

    def kind_hash(self, text, at):
        """It is made from the tenant's values. `tests/recordings.rs` does the same to what is printed."""
        return "(hash)" if re.fullmatch(r"[0-9a-f]{64}", text) else self.stop(at, "not a hash")

    def kind_definition(self, text, at):
        """The definition as text, in a list. `paflow` does not read it there."""
        return "{}"

    def kind_token(self, text, at):
        """The whole of it: it can hold ids, cookies and names in any encoding."""
        return self.note(text, f"made-up-token-{self.number('token', text)}")

    def kind_link(self, text, at):
        try:
            parts = urllib.parse.urlsplit(text)
        except ValueError:
            # Its own words hold the host.
            return self.stop(at, "a link that cannot be read")
        if parts.scheme != "https" or parts.fragment or parts.netloc != parts.hostname:
            return self.stop(at, "a link in a form that is not known")
        host = self.host(parts.hostname, at)
        target = self.target(parts.hostname, parts.path + ("?" + parts.query if parts.query else ""), at)
        return f"https://{host}{target}"

    def target(self, host, text, at):
        """The path and the query of an address. Both are written in one way, so that a link and the request that
        follows it stay the same text."""
        if service_of(host) == "run-content":
            made = self.kind_content(f"https://{host}{text}", at)
            return made and "/" + made.split("/", 3)[3]
        path, _, query = text.partition("?")
        path = urllib.parse.unquote(path)
        route = route_of(host, path)
        if not route:
            return self.stop(at, "a path that is not in ROUTES")
        kinds = {"{run}": self.kind_run, "{step}": self.kind_step, "{round}": self.kind_round}
        made = [urllib.parse.quote(kinds[part](segment, at) or "", safe="") if part in kinds else part if "{id}" not in part else
                part.replace("{id}", urllib.parse.quote(self.kind_id(id_in(part, segment), at) or "", safe=""))
                for part, segment in zip(route.path.split("/"), path.split("/"))]
        pairs = []
        for number, pair in enumerate(query.split("&") if query else [], 1):
            name, _, value = pair.partition("=")
            # The flow service writes the spaces of a filter in its links as `+`.
            name = urllib.parse.unquote(name)
            value = (urllib.parse.unquote_plus if name == "$filter" else urllib.parse.unquote)(value)
            if name not in tables.QUERY:
                self.stop(at, f"query parameter {number} is not in QUERY", name)
                continue
            new = self.value(tables.QUERY[name], value, f"{at}, {name}")
            pairs.append(f"{name}={urllib.parse.quote(new or '', safe='')}")
        return "/".join(made) + ("?" + "&".join(pairs) if pairs else "")

    def kind_filter(self, text, at):
        """One of the filters of `src/`, or rows asked for by their id."""
        if text in tables.FILTERS:
            return text
        # The runs of one flow.
        found = re.fullmatch(r"_workflow_value eq (\S+)", text)
        if found:
            made = self.kind_id(found[1], at)
            return made and f"_workflow_value eq {made}"
        found = re.fullmatch(r"componenttype eq 29 and _solutionid_value eq (\S+)", text)
        if found:
            made = self.kind_id(found[1], at)
            return made and f"componenttype eq 29 and _solutionid_value eq {made}"
        found = re.fullmatch(r"(schemaname|connectionreferencelogicalname) eq '(\w+)'", text)
        if found:
            return f"{found[1]} eq '{self.kind_name(found[2], at)}'"
        found = re.fullmatch(r"_environmentvariabledefinitionid_value eq (\S+)", text)
        if found:
            made = self.kind_id(found[1], at)
            return made and f"_environmentvariabledefinitionid_value eq {made}"
        made = []
        for part in text.split(" or "):
            column, _, one = part.partition(" eq ")
            if column not in ("workflowid", "systemuserid", "teamid", "azureactivedirectoryobjectid"):
                return self.stop(at, "a filter that is not in FILTERS", text)
            made.append(f"{column} eq {self.kind_id(one, at)}")
        return " or ".join(made)

    def kind_told(self, text, at):
        """A sentence of `paflow`: values that are known by now, and words of its source. Nothing else."""
        if text.startswith("changes $"):
            made = self.kind_place(text.removeprefix("changes "), at)
            return made and f"changes {made}"
        text = re.sub(rf"(?<=\bit was read at ){TIME.pattern}(?=\. )", READ_AT, text)
        # Something as short as `US` or `002` would be found in ordinary words.
        known = sorted((value for value in self.replaced if len(value) > 3), key=len, reverse=True)
        pattern = re.compile(r"(?<!\w)(" + "|".join(map(re.escape, known)) + r")(?!\w)", re.I)
        parts = pattern.split(text)
        for own in parts[::2]:
            # A code that the service gave, such as `0x80040217`.
            own = re.sub(r"(?<!\w)(?:" + "|".join(sorted(tables.CODES)) + r")(?!\w)", " ", own)
            self.sentences.append((at, own))
            # The only numbers that `paflow` says are a status, after `HTTP`, and how long runs are kept.
            plain = re.sub(r"\bHTTP [1-5]\d\d\b|\blast 30 days\b|\bfor 30 days\b|\bthe newest 10 runs\b|\bin 1 place:|^1 flow uses it: ", " ", own)
            if re.search(r"\d", plain):
                return self.stop(at, "a number that is not a status")
            if re.search(r"[^\w .,:;()'\"/<>=|_-]", plain):
                return self.stop(at, "a character that no sentence of paflow has")
            for word in re.findall(r"[^\W\d_]+", plain):
                if word not in vocabulary():
                    return self.stop(at, "a word that is neither known nor in the source of paflow", word)
        return "".join(part if number % 2 == 0 else self.replaced[part.casefold()] for number, part in enumerate(parts))

    def short_values(self):
        """Stops where a sentence has a value too short to be replaced there. Known only at the end."""
        short = [re.escape(value) for value in self.replaced if len(value) <= 3]
        for at, own in self.sentences:
            if short and re.search(r"(?<!\w)(?:" + "|".join(short) + r")(?!\w)", own, re.I):
                self.stop(at, "a short value of the tenant")

    # The parts of a recording.

    def exchange(self, raw, at):
        for name in raw["otherRequestHeaders"] + raw["otherHeaders"]:
            if name not in tables.LEFT_OUT and not name.startswith(tables.LEFT_OUT_PREFIXES):
                self.stop(at, "a header that is not in LEFT_OUT", name)
        path = urllib.parse.unquote(raw["target"].partition("?")[0])
        route = route_of(raw["host"], path)
        known = [one for one in tables.CHANGES if route and (one.service, one.path) == (route.service, route.path)
                 and one.method == raw["method"]]
        # A row is changed in several ways, and the fields tell which.
        fields = set((raw["request"] or {}).get("json") or {})
        change = next((one for one in known if set(one.body or {}) == fields), known[0] if known else None)
        if raw["method"] != "GET" and not change:
            self.stop(at, "a change that is not in CHANGES")
        sent = raw["request"]
        if (sent is None) != (change is None or change.body is None) or sent and "json" not in sent:
            self.stop(at, "a request with another body than its route has")
        # `paflow` tells the ids of a request only when it was refused.
        kept = {name: value for name, value in raw["headers"].items()
                if raw["status"] >= 400 or tables.RESPONSE_HEADERS.get(name) != "request id"}
        made = {
            "method": change.method if change else "GET",
            "host": self.host(raw["host"], f"{at} host"),
            "target": self.target(raw["host"], raw["target"], f"{at} address"),
            "requestHeaders": self.object(tables.REQUEST_HEADERS, raw["requestHeaders"], f"{at} request headers"),
            "status": raw["status"],
            "headers": self.object(tables.RESPONSE_HEADERS, kept, f"{at} headers"),
        }
        if change and change.body and sent and "json" in sent:
            made["request"] = self.value(change.body, sent["json"], f"{at} request")
        answer = raw["response"]
        if answer and "json" not in answer:
            self.stop(at, "a body that is not JSON")
        elif answer and service_of(raw["host"]) == "run-content" and raw["status"] == 200:
            # As text, since `True == 1` here.
            if json.dumps(answer["json"]) in map(json.dumps, tables.CONTENTS):
                made["response"] = answer["json"]
            else:
                self.stop(at, "a content that is not in CONTENTS")
        elif answer:
            table = tables.ERROR if raw["status"] >= 400 else route and route.answer
            if table:
                made["response"] = self.value(table, answer["json"], f"{at} answer")
        return made

    def output(self, args, shown, at):
        if shown is None:
            return None
        # A plan that nobody approved is printed with its error.
        planned = isinstance(shown, dict) and "error" in shown and "results" in shown
        if isinstance(shown, dict) and "error" in shown and not planned:
            return self.value(tables.FAILURE, shown, at)
        results = next((table for start, table in tables.OUTPUT.items() if tuple(args[:len(start)]) == start), None)
        if results is None:
            return self.stop(at, "the output of a command that is not in OUTPUT")
        return self.value({"results": results, "count": "number", "outcome": tables.OUTCOME,
                           **(tables.FAILURE if planned else {})}, shown, at)


# The search for what is left.

def spellings(word):
    """How a word looks, folded: as it is, in hex, and in base64 wherever it starts in a longer text."""
    word = unicodedata.normalize("NFC", word)
    raws = {form.encode(code) for form in (word, word.lower(), word.upper()) for code in ("utf-8", "utf-16-le")}
    yield word.casefold()
    if GUID.fullmatch(word):
        bare = uuid.UUID(word)
        yield bare.hex
        raws |= {bare.bytes, bare.bytes_le} | {form.encode(code) for form in (bare.hex, bare.hex.upper())
                                              for code in ("utf-8", "utf-16-le")}
    for raw in raws:
        # Two letters in hex are too short to tell from chance.
        if len(raw) > 2:
            yield raw.hex()
        if len(raw) > 3:
            yield base64.b64encode(raw).decode().casefold()
        for before in range(3):
            code = base64.b64encode(b"\0" * before + raw).decode()
            # Leaves out the characters that depend on what is before and after.
            inside = code[(0, 2, 3)[before]:(len(raw) + before) * 8 // 6]
            if len(inside) >= 8:
                yield inside.casefold()
                yield inside.replace("+", "-").replace("/", "_").casefold()


def readable(raw):
    for code in ("utf-8", "utf-16-le"):
        try:
            text = raw.decode(code)
        except ValueError:
            continue
        if text and all(character.isprintable() or character.isspace() for character in text):
            yield text


def layers(text, depth=0):
    """The text, what is encoded in it, and what is encoded in that."""
    text = unicodedata.normalize("NFC", text)
    yield text
    if depth == 6:
        return
    plain = {urllib.parse.unquote(text), html.unescape(text)}
    if "\\" in text:
        # However often JSON was put in JSON. A character can be two escapes.
        plainer = re.sub(r"\\+u([0-9a-fA-F]{4})", lambda found: chr(int(found[1], 16)), text)
        plainer = plainer.encode("utf-16", "surrogatepass").decode("utf-16", "replace")
        plain.add(re.sub(r"\\+/", "/", plainer))
    for other in plain - {text}:
        yield from layers(other, depth + 1)
    for word in set(re.findall(r"[A-Za-z0-9+/_-]{8,}", text)):
        for part in {word, *word.split("/")}:
            raws = []
            if re.fullmatch(r"(?:[0-9a-fA-F]{2}){6,}", part):
                raws.append(bytes.fromhex(part))
            if len(part) >= 8 and len(part) % 4 != 1:
                raws.append(base64.urlsafe_b64decode(part.replace("+", "-").replace("/", "_") + "=" * (-len(part) % 4)))
            for raw in raws:
                for inner in readable(raw):
                    yield from layers(inner, depth + 1)


def strings(value, at="recording"):
    if isinstance(value, str):
        yield at, value
    elif isinstance(value, list):
        for number, item in enumerate(value):
            yield from strings(item, f"{at}[{number}]")
    elif isinstance(value, dict):
        for number, (name, item) in enumerate(value.items(), 1):
            yield f"{at}, name {number}", name
            yield from strings(item, f"{at}, value {number}")


# A long public address, which looks like encoded text.
# The same words in every definition, which can also be in a string of JSON.
SCHEMA = re.compile(r"(?<![\w+/=-])(?:" + "|".join(map(re.escape, tables.DEFINITION["$schema"])) + r")(?![\w+/=-])")


LONG_NAMES = re.compile(r"(?:(?<![A-Za-z0-9+_=-])|(?<=%%2C))(?:%s)(?![A-Za-z0-9+_=-])" % "|".join(map(re.escape, tables.LONG_NAMES)))


def left(document, settings, replaced=()):
    """Where something private is, in any string of a finished recording. Gives places and no values."""
    public = tables.words([tables.TYPES, *(route.answer for route in tables.ROUTES), *tables.OUTPUT.values(), tables.ERROR])
    public = {word.casefold() for word in public} | {word.casefold() for word in vocabulary()}
    # A name such as `Default` is an ordinary word too, and tells nothing.
    others = {settings.account.partition("@")[0].casefold(), *replaced}
    words = settings.words() | {word for word in others if len(word) > 3 and word not in public}
    needles, short = set(), set()
    for word in words:
        folded = unicodedata.normalize("NFC", word).casefold()
        if len(folded) < 5:
            short.add(folded)
            needles |= set(spellings(word)) - {folded}
        else:
            needles |= set(spellings(word))
    for at, text in strings(document):
        if STAND_INS.fullmatch(text) or SCHEMA.fullmatch(text) or text in tables.KINDS | tables.CONNECTORS:
            continue
        for layer in layers(text):
            rest = STAND_INS.sub(" ", SCHEMA.sub(" ", layer))
            folded = rest.casefold()
            if any(needle in folded for needle in needles) or any(
                    re.search(rf"(?<![^\W\d_]){re.escape(word)}(?![^\W\d_])", folded) for word in short):
                yield f"{at}: a value of the tenant"
            elif any(found[0] != NOBODY for found in GUID.finditer(rest)) or BARE_GUID.search(rest):
                yield f"{at}: an id that is not made up"
            elif re.search(r"eyJ[\w-]{8,}|[^\s@\"]+@(?!odata\.(?:context|etag|nextLink|bind|count)\b)[\w-]+\.[\w.-]+|"
                           r"[\w-]+\.(?:crm\d*\.dynamics|onmicrosoft|sharepoint)\.com|environment\.api\.powerplatform", rest):
                yield f"{at}: a token, an address or a host"
            elif re.search(r"[A-Za-z0-9+/_=-]{40,}", LONG_NAMES.sub(" ", rest)):
                yield f"{at}: a long encoded text"
            else:
                continue
            break


@functools.cache
def scenario_words():
    return set(re.findall(r'"[^"\n]*"', (ROOT / "tests/live/scenarios.py").read_text(encoding="utf-8")))


def capture(folder):
    """A raw capture as (its description, [(step, [exchange, …]), …])."""
    told = json.loads((folder / "steps.json").read_text(encoding="utf-8"))
    return told, [(step, [json.loads(path.read_text(encoding="utf-8")) for path in sorted(folder.glob(f"{number:03}-*.json"))])
                  for number, step in enumerate(told["steps"], 1)]


def clean(folder, settings):
    """The public form of one capture, and what is wrong with it."""
    told, steps = capture(folder)
    if not told["good"]:
        return None, [Unrecognised("the run", "did not end as expected, so it is no recording")]
    cleaner, made = Cleaner(settings), []
    cleaner.times(text for _, exchanges in steps for raw in exchanges for _, text in strings(raw["response"]))
    for number, (step, exchanges) in enumerate(steps, 1):
        at = f"step {number}"
        if len(exchanges) != step["exchanges"]:
            cleaner.stop(at, "not every exchange of the run is there")
        for arg in step["args"]:
            if arg != "--json" and json.dumps(arg) not in scenario_words():
                cleaner.stop(at, "an argument that is not in scenarios.py")
        exchanges = [cleaner.exchange(raw, f"{at}, exchange {count}") for count, raw in enumerate(exchanges, 1)]
        made.append({
            "args": step["args"], "exchanges": exchanges, "exit": step["exit"],
            "stdout": cleaner.output(step["args"], step["stdout"], f"{at}, output"),
            "stderr": cleaner.value("told", saved_note(step["stderr"]), f"{at}, standard error"),
        })
    cleaner.short_values()
    document = {"synthetic": False, "recorded": str(datetime.date.fromisoformat(told["recorded"])), "steps": made}
    problems = cleaner.problems or [Unrecognised(*place.split(": ", 1))
                                    for place in left(document, settings, cleaner.replaced)]
    return document, problems


def saved_note(text):
    """The note of `flow delete` without its path."""
    lines = text.split("\n")
    for number, line in enumerate(lines):
        if line.startswith(SAVED_NOTE) and SAVED_COPY.fullmatch(line.removeprefix(SAVED_NOTE)):
            lines[number] = SAVED_NOTE + SAVED
    return "\n".join(lines)


def captures(name, wanted):
    """The folders of the scenarios in one run."""
    if not re.fullmatch(r"[a-z0-9]+", name):
        sys.exit("the name of a run is small letters and digits")
    folders = {path.parent.name: path.parent for path in sorted((LIVE / name).glob("*/steps.json"))}
    if missing := set(wanted) - set(folders):
        sys.exit(f"not captured: {', '.join(sorted(missing))}")
    if not folders:
        sys.exit("nothing was captured: run tests/live/run.py first")
    return {scenario: folder for scenario, folder in folders.items() if not wanted or scenario in wanted}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--from", dest="run", default="recorded", metavar="NAME", help="the run to read: target/live/NAME")
    parser.add_argument("--show", action="store_true", help="also print unknown names and words, which can be private")
    parser.add_argument("scenarios", nargs="*")
    options = parser.parse_args()
    settings, failed = tenant.read(), False
    for name, folder in captures(options.run, options.scenarios).items():
        document, problems = clean(folder, settings)
        if problems:
            failed = True
            print(f"{name}: not written")
            for problem in problems:
                shown = f": {problem.shown!r}" if options.show and problem.shown is not None else ""
                print(f"  {problem}{shown}")
            continue
        text = json.dumps(document, indent=1, sort_keys=True, ensure_ascii=False) + "\n"
        (RECORDINGS / f"{name}.json").write_text(text, encoding="utf-8")
        print(f"{name}: {len(document['steps'])} steps. Read the difference before you commit it")
    sys.exit(failed)


if __name__ == "__main__":
    main()
