fn main() {
    println!("cargo:rerun-if-changed=proto/sync.proto");
    #[cfg(all(feature = "protocol", not(feature = "grpc")))]
    prost_build::Config::new()
        .btree_map([".marmot.sync.v1.SolveSettings.minimum_hallpasses"])
        .compile_protos(&["proto/sync.proto"], &["proto"])
        .expect("compile snapshot messages");
    #[cfg(feature = "grpc")]
    {
        let builder = tonic_prost_build::configure().btree_map(".marmot.sync.v1.SolveSettings.minimum_hallpasses");
        #[cfg(feature = "server")]
        let builder = builder.file_descriptor_set_path(
            std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("build output directory")).join("sync.bin"),
        );
        builder.compile_protos(&["proto/sync.proto"], &["proto"]).expect("compile snapshot sync protocol");
    }
}
