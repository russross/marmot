fn main() {
    let proto = "../../proto/sync.proto";
    println!("cargo:rerun-if-changed={proto}");
    let mut config = prost_build::Config::new();
    // Records and typed changes cross the JS boundary. Protobuf stays in Rust.
    for name in [
        "DependentInfo",
        "DependentList",
        "Term",
        "Room",
        "Slot",
        "Section",
        "Meeting",
        "SectionMeeting",
        "PreparedMeeting",
        "PreparedJoin",
        "FacultyEffect",
        "RoomShare",
        "RoomException",
        "FacultyRoster",
        "FacultyOverlap",
        "RoomPenalty",
        "RoomTag",
        "SlotTag",
        "Faculty",
        "WorkloadRelease",
        "TeachingAllocation",
        "AvailabilityWindow",
        "FacultyAvailability",
        "Department",
        "Program",
        "Building",
        "Course",
        "ConflictGroup",
        "StudentGroup",
        "StudentRequirement",
        "AntiConflict",
        "SectionConflict",
        "FacultyPreference",
        "FacultyPreferenceList",
        "Diagnostic",
        "Assignment",
        "Placement",
        "PlacementScore",
        "SolveMetadata",
        "PreferenceReport",
        "AuthorizationState",
        "CustomPolicy",
        "PolicyGroup",
        "PolicyRole",
        "PolicyRoleAssignment",
        "RoleConfiguration",
        "SchedulingGrant",
        "SchedulingRestriction",
        "PolicyScope",
        "ProgramScope",
        "PolicyChange",
        "DepartmentAccess",
        "SchedulingClosure",
        "SubmissionEvent",
        "SubmissionHistory",
        "CollegeRoleChange",
        "ProposedPlacement",
        "ScoreProtection",
        "SolveSettings",
        "SolveStatus",
        "CoverageReport",
        "FixedAbsence",
        "Omission",
        "PlacementTrial",
        "MeetingChoice",
        "Displacement",
        "RequiredMatch",
        "SolvePreview",
        "SolveId",
        "SolverWorker",
        "WorkerDirectory",
        "Root",
        "Empty",
    ] {
        config.type_attribute(name, "#[derive(serde::Serialize, serde::Deserialize)]");
    }
    config.enum_attribute("PolicyScope.target", "#[derive(serde::Serialize, serde::Deserialize)]");
    config.enum_attribute("PolicyScope.target", "#[serde(rename_all = \"snake_case\")]");
    config.enum_attribute("PolicyChange.change", "#[derive(serde::Serialize, serde::Deserialize)]");
    config.enum_attribute("PolicyChange.change", "#[serde(rename_all = \"snake_case\")]");
    config.type_attribute("Record", "#[derive(serde::Deserialize)]");
    config.type_attribute("Change", "#[derive(serde::Deserialize)]");
    config.enum_attribute("Record.value", "#[derive(serde::Serialize, serde::Deserialize)]");
    config.enum_attribute("Record.value", "#[serde(rename_all = \"snake_case\")]");
    config.compile_protos(&[proto], &["../../proto"]).expect("compile browser sync protocol");
}
