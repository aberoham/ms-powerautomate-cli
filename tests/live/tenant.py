"""The real values of the tenant made for tests, from environment variables. Nothing here writes them anywhere.

`docs/live-tests.md` says what each variable is. A complaint names the variable and never its value.
"""

import os
import re
import sys
from dataclasses import dataclass

GUID = re.compile(r"[0-9a-fA-F]{8}-(?:[0-9a-fA-F]{4}-){3}[0-9a-fA-F]{12}")
ORGANISATION = re.compile(r"[a-z0-9-]+\.crm\d*\.dynamics\.com")
ADDRESS = re.compile(r"[^@\s]+@[^@\s]+\.[^@\s]+")
RUN = re.compile(r"\d{29}[Cc][A-Z]\d{2}")
PREFIX = "PAFLOW_LIVE_"


@dataclass(frozen=True)
class Tenant:
    tenant_id: str
    client_id: str
    user_id: str
    account: str
    env_id: str
    env_name: str
    flow_id: str
    flow_service_id: str
    flow_name: str
    # Has a flow whose name starts with `paflow-`.
    solution_name: str
    # In the default environment, which has no database.
    bare_flow_id: str
    # Has the definition in `run-flow.json`, and this run of it ended.
    run_flow_id: str
    run_id: str
    # Uses a connection by a reference, and is shared with a team in Dataverse.
    bound_flow_id: str
    org_id: str
    # A variable with a text, set in this environment to the first of `tables.VALUE_TEXTS`. Only flows of whoever is signed in use it.
    variable_name: str
    variable_id: str
    # The row that holds what this environment has set for it.
    variable_value_id: str
    # A reference that is bound to the first of two connections of whoever is signed in. Only flows of theirs use it.
    reference_name: str
    reference_id: str
    first_connection: str
    second_connection: str
    # Signs in as itself, with a certificate.
    application_id: str
    org_host: str
    # Words that must never be left, such as the names of the organisation and of people.
    private: tuple

    def words(self):
        """Every value that must not be in a recording. The name in the account can be an ordinary word, such as
        `admin`, so `clean.py` looks at it on its own."""
        domain = self.account.split("@")[1]
        return {self.tenant_id, self.client_id, self.user_id, self.account, domain, domain.split(".")[0],
                self.env_id, self.env_name, self.flow_id, self.flow_service_id, self.flow_name, self.solution_name,
                self.bare_flow_id, self.run_flow_id, self.run_id, self.bound_flow_id, self.org_id, self.variable_name, self.variable_id, self.variable_value_id, self.reference_name, self.reference_id, self.first_connection, self.second_connection, self.application_id, self.org_host, self.org_host.split(".")[0], *self.private}


def read(variables=os.environ):
    wrong = []

    def one(name, form=None):
        text = variables.get(PREFIX + name, "").strip()
        if not text or form and not form.fullmatch(text):
            wrong.append(PREFIX + name)
        return text

    found = Tenant(
        tenant_id=one("TENANT_ID", GUID).lower(), client_id=one("CLIENT_ID", GUID).lower(),
        user_id=one("USER_ID", GUID).lower(), account=one("ACCOUNT", ADDRESS),
        env_id=one("ENV_ID", GUID).lower(),
        # A short name could be a part of an ordinary word, and nobody could tell whether it is left.
        env_name=one("ENV_NAME", re.compile(r".{6,}")),
        flow_id=one("FLOW_ID", GUID).lower(), flow_service_id=one("FLOW_SERVICE_ID", GUID).lower(), flow_name=one("FLOW_NAME", re.compile(r"paflow-.+")),
        solution_name=one("SOLUTION_NAME", re.compile(r"paflow-.+")),
        bare_flow_id=one("BARE_FLOW_ID", GUID).lower(),
        run_flow_id=one("RUN_FLOW_ID", GUID).lower(), run_id=one("RUN_ID", RUN),
        bound_flow_id=one("BOUND_FLOW_ID", GUID).lower(),
        variable_name=one("VARIABLE_NAME", re.compile(r"paflow_\w+")), variable_id=one("VARIABLE_ID", GUID).lower(),
        variable_value_id=one("VARIABLE_VALUE_ID", GUID).lower(),
        reference_name=one("REFERENCE_NAME", re.compile(r"paflow_\w+")), reference_id=one("REFERENCE_ID", GUID).lower(),
        first_connection=one("FIRST_CONNECTION", re.compile(r"[0-9a-f]{32}")), second_connection=one("SECOND_CONNECTION", re.compile(r"[0-9a-f]{32}")),
        org_id=one("ORG_ID", GUID).lower(), application_id=one("APPLICATION_ID", GUID).lower(), org_host=one("ORG_HOST", ORGANISATION),
        private=tuple(word.strip() for word in one("PRIVATE").split(";") if word.strip()))
    if not found.private or any(len(word) < 3 for word in found.private):
        wrong.append(PREFIX + "PRIVATE")
    if wrong:
        sys.exit(f"not set, or not in the form that docs/live-tests.md gives: {', '.join(wrong)}")
    return found
