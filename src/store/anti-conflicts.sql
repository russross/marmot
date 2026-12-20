CREATE TABLE IF NOT EXISTS anti_conflict (
    department TEXT NOT NULL REFERENCES department(name) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    program TEXT NOT NULL REFERENCES program(name) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    name TEXT NOT NULL CHECK(length(trim(name)) > 0),
    section TEXT NOT NULL REFERENCES meeting_selector(code) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    priority INTEGER NOT NULL CHECK(priority BETWEEN 0 AND 9),
    PRIMARY KEY(department, program, name),
    FOREIGN KEY(program, department) REFERENCES program(name, department) DEFERRABLE INITIALLY DEFERRED
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS anti_conflict_course (
    department TEXT NOT NULL, program TEXT NOT NULL, name TEXT NOT NULL,
    target TEXT NOT NULL REFERENCES course(code) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    PRIMARY KEY(department, program, name, target),
    FOREIGN KEY(department, program, name) REFERENCES anti_conflict ON UPDATE CASCADE ON DELETE CASCADE
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS anti_conflict_section (
    department TEXT NOT NULL, program TEXT NOT NULL, name TEXT NOT NULL,
    target TEXT NOT NULL REFERENCES meeting_selector(code) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    PRIMARY KEY(department, program, name, target),
    FOREIGN KEY(department, program, name) REFERENCES anti_conflict ON UPDATE CASCADE ON DELETE CASCADE
) STRICT, WITHOUT ROWID;
