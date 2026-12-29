plugins {
    id("com.android.application")
}

android {
    namespace = "com.cloudbrain.app"
    compileSdk = 35

    defaultConfig {
        applicationId = "com.cloudbrain.app"
        minSdk = 26
        targetSdk = 35
        versionCode = 6
        versionName = "2.2"
    }
    buildTypes {
        release { isMinifyEnabled = false }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

dependencies {
    implementation("androidx.webkit:webkit:1.12.1")
}
