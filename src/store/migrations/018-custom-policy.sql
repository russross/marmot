CREATE TABLE IF NOT EXISTS custom_policy (
    name TEXT PRIMARY KEY CHECK(length(trim(name))>0),
    source TEXT NOT NULL CHECK(length(trim(source))>0),
    author TEXT NOT NULL REFERENCES account(name) ON UPDATE CASCADE ON DELETE RESTRICT
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS policy_group (name TEXT PRIMARY KEY) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS policy_group_member (
    group_name TEXT NOT NULL REFERENCES policy_group(name) ON DELETE CASCADE,
    account TEXT NOT NULL REFERENCES account(name) ON UPDATE CASCADE ON DELETE CASCADE,
    PRIMARY KEY(group_name,account)
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS policy_role (name TEXT PRIMARY KEY) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS policy_role_action (
    role TEXT NOT NULL REFERENCES policy_role(name) ON DELETE CASCADE,
    action TEXT NOT NULL,
    PRIMARY KEY(role,action)
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS policy_role_assignment (
    name TEXT PRIMARY KEY,
    role TEXT NOT NULL REFERENCES policy_role(name) ON DELETE CASCADE,
    account TEXT REFERENCES account(name) ON UPDATE CASCADE ON DELETE CASCADE,
    group_name TEXT REFERENCES policy_group(name) ON DELETE CASCADE,
    issuer TEXT NOT NULL REFERENCES college_administrator(account) ON UPDATE CASCADE ON DELETE CASCADE,
    scope TEXT NOT NULL CHECK(scope IN ('term','department','record')),
    resource TEXT,
    within_department TEXT,
    program_subject TEXT,
    department_kind TEXT NOT NULL DEFAULT 'department' CHECK(department_kind='department'),
    CHECK((account IS NULL) <> (group_name IS NULL)),
    CHECK((scope='term') = (resource IS NULL)),
    FOREIGN KEY(scope,resource) REFERENCES authorization_resource(kind,name) ON UPDATE CASCADE ON DELETE CASCADE,
    FOREIGN KEY(department_kind,within_department) REFERENCES authorization_resource(kind,name) ON UPDATE CASCADE ON DELETE CASCADE
) STRICT, WITHOUT ROWID;
