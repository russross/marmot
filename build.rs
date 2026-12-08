fn main() {
    #[cfg(feature = "grpc")]
    tonic_prost_build::compile_protos("proto/sync.proto").expect("compile snapshot sync protocol");
}
